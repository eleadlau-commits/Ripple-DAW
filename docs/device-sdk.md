# The Device SDK and the DSP crate (M27 W1)

Step 1 of the platform plan (the architecture doc, option A): what a device is written against,
and the pure arithmetic it uses, are their own crates. The engine depends on both and re-exports
them where they always were, so no other crate and nothing in the page had to move.

```
ripple-dsp            pure arithmetic, no engine types, no allocation on the audio thread
  ^
ripple-device-sdk     Unit, Ctx, MakeCtx, KindInfo, Instrument, InstrumentCtx, InstrumentInfo,
  ^                   events (NoteEvent, EventKind, Sample, FxClock), external I/O
ripple-engine         graph, clips, transport, routing, racks, PDC, the registry, every device
  ^
ripple-wasm, ripple-native, ripple-host, ripple-plugin, ...
```

## `ripple-dsp`

| Module | What |
|---|---|
| `biquad` | RBJ coefficients (`peak`, shelves, passes, each with an `_at(.., fs)` twin), `Biquad`, `magnitude_at` |
| `svf` | the TPT state-variable filter (`Svf`, `SvfCoefs`, `svf_g` / `svf_g_at`, `svf_k`, `filter_magnitude`) |
| `lfo` | `Shape`, `Lfo`, `lfo_step` / `lfo_step_at`, `synced_phase` |
| `smooth` | `coef_ms(_at)`, `one_pole(_at)`, `glide_step`, `dc_pole(fs)`, `rescale_pole(pole, fs)` |
| `gain`, `mix` | dB, soft clip, flush; pan laws, curves, bend and vibrato, fades, macro curves |
| `interp` | `hermite`, `read_ring`, `note_hz`, `ring_for(frames, fs)`, `scale_frames(frames, fs)` |
| `oversample` | the half-band 2x oversampler and its latency |
| `convolution`, `pvoc`, `simd` | partitioned convolution, the phase vocoder (FFT), the SIMD lanes |

`STANDARD_RATE` (48 000) is the rate the standard setup runs at and the rate every
`_at`-less helper assumes. `Clock` (the song position a block starts at) lives here too.

## `ripple-device-sdk`

Today's `chain::Unit`, `KindInfo`, `MakeCtx`, `Ctx`, `instrument::Instrument` and
`InstrumentInfo`, unchanged, plus three things:

- **`Ctx::sample_rate`** and **`MakeCtx::sample_rate`** (f32): the rate the device runs at.
- **`InstrumentCtx { voices, sample_rate }`**: an instrument's maker now takes
  `fn(&InstrumentCtx) -> Box<dyn Instrument>` (was `fn(usize)`). `InstrumentCtx::standard(voices)`
  is the standard rate.
- **`Unit::reset`**: forget everything that rings (a host's stop, a change of rate). It
  defaults to `midi_reset`, so no device had to change; nothing in the engine calls it yet. The
  plug-in shell will, on its host's reset.

The SDK is what device packs and other apps (Livestage) will depend on at a pinned tag: **add to
it, don't change it.** A new optional method with a default, a new field on a context, a new
`const fn` option on `KindInfo` are additions; renaming or re-typing anything is not.

## The sample rate

Every device in `src/kinds/` and the two instruments `analog.rs` and `electric.rs` read their
rate from their context:

- the maker passes it on (`|m| Box::new(X::at_rate(m.sample_rate))`,
  `|m| Box::new(Synth::at_rate(m.voices, m.sample_rate))`), the device keeps it (`fs: f32`) and
  every coefficient, time in frames and buffer size is worked out from it;
- buffers are sized for the rate (`ring_for(RING, fs)`: the same power of two at 48 kHz), and a
  ring's mask comes from its length;
- per-frame constants tuned at 48 kHz (a DC blocker's 0.995) go through `rescale_pole` /
  `dc_pole`, which return them unchanged at 48 kHz;
- `X::new()` and `Default` stay at the standard rate, and every rate-dependent helper keeps its
  old name (standard rate) beside an `_at(.., fs)` twin, so the tests did not change.

At 48 kHz every one of these gives the same bits as before (a runtime `fs` equal to the old
constant is the same IEEE arithmetic; `scale_frames` works in f64), which the bit-exact and
golden tests confirm.

**Still at the standard rate** (M28, or retired with the legacy kinds):

- the shared modules the legacy kinds and the built-in synths use: `shifter`, `vocoder`,
  `spectral` (Stft), and the built-in instruments (`synth.rs`, `sampler.rs`, `wavetable.rs`,
  `fm.rs`, `corpus.rs`). All 53 legacy kinds are files of their own in `src/kinds/` on the
  context's rate since M28: the 34 that lived in `units.rs`, `fx.rs`, `effects.rs`,
  `devices.rs`, `inserts.rs`, `midifx.rs`, `modulators.rs`, `chain.rs` and `instparams.rs` (EQ
  to Redux, the MIDI effects, the racks, the modulators and the instruments' parameters'
  holders; legacy-a) and the 19 of `fx2`/`fx3`/`fx4` (legacy-b, below); the old modules
  re-export them under their old names, and the track's built-in chain (`devices::Chain`,
  `effects::Effects`) makes them at the engine's rate;
- the Limiter's 64-frame look-ahead (the master's: 1.33 ms at 48 kHz, 0.67 ms at 96 kHz);
- Pd devices run at Pd's own rate (libpd is opened at 48 kHz);
- frame counts fixed in a few devices: Transient Shaper's 96-frame lookahead, External FX's
  line and ping lengths, the 2048-frame string lines of Meld, Poli's chorus and Tension (the
  lowest notes clamp above 48 kHz);
- per-sample constants inside Drum Synth's models (one-pole coefficients such as 0.1, 0.002) and
  Tension's hammer and pick in frames: their explicit times are converted, these are not.
- effects rounds two to four (M28, legacy-b: Echo, Drum Buss, Roar, Shifter, Vocoder, Hybrid
  Reverb, Beat Repeat, Grain Delay, Amp, Cabinet, Corpus, Spectral Resonator, Spectral Time,
  Pedal, Erosion, Vinyl Distortion, Resonators, Spectrum, Tuner) are each a file in `src/kinds/`
  on the context's rate (`tests/legacy_rates.rs` plays each at 44.1 and 96 kHz against 48 kHz).
  What stays in frames: the spectral devices' 2048-frame transform and hop (`spectral.rs`;
  their frequencies, times and decays follow the rate), Shifter's 48-frame match window and the
  Hilbert transformer's coefficients (its band is a share of the rate), Roar's oversampler and
  96-frame shortest feedback, Beat Repeat's and Shifter's 32/56-frame minimums. Hybrid
  Reverb's buffers are made by `Memory::make`, which takes no rate, so the engine makes them at
  its own (`HybridMemory::new_at` makes them at any other); its algorithmic part is still
  `fx::Reverb` at the standard rate, and a user response is expected at the engine's rate. The
  Tuner's `pitch_of_at` looks down to 30 Hz up to 48 kHz (57 Hz at 96 kHz).

The engine itself still runs at `SAMPLE_RATE` and passes it everywhere; nothing is heard at
another rate until a host (the plug-in shell first) passes its own.

## Proposal: one manifest per device (M28)

Today a device's parameters are written three times: its settings struct in Rust
(`from_floats` order), its page module (`core/devices/<name>.js`: `layout`, `params`,
`settingsOf` ranges and defaults) and, for plug-ins, `ripple-plugin/src/spec.rs` (`Field`s).
Three tests keep them in step. The manifest makes the Rust one the only one.

**Where.** Beside the device, in its engine file, as a `const`:

```rust
pub const MANIFEST: Manifest = Manifest {
    code: 22,                       // saved in songs: never change
    key: "autoPan",                 // the page's saved `kind`
    name: "Auto Pan",
    role: Role::Audio,
    tags: &["modulation", "stereo"],   // for builds and the browser (era, genre, role)
    about: "Moves the sound between left and right with two LFOs, ...",
    fields: &[
        Field::toggle("on", "On", false).hidden(),
        Field::linear("amount", "Amount", 0.0, 1.0, 0.5).unit("%").automate(),
        Field::choice("shape", "Shape", LFO_SHAPES, "sine"),
        Field::toggle("sync", "Sync", true),
        Field::log("rate", "Rate", 0.01, 40.0, 1.0).unit("Hz").automate(),
        Field::log("beats", "Beats", 1.0 / 32.0, 16.0, 1.0).beats(),
        Field::linear("phase", "Phase", 0.0, 360.0, 180.0).unit("°").automate(),
        // ... in from_floats order; only ever added at the end
    ],
    presets: &[("Eighth Note Pan", &[("beats", 0.5), ("amount", 0.8)]), /* ... */],
    card: Card::Custom("autopan"),  // or Card::Grid(&[..]) for a generated one
    check: Check { heard: &[("amount", 1.0), ("sync", 0.0)] },
};
```

`Field` is `ripple-plugin`'s `Field` moved into the SDK (key, host name, min, max, default, unit,
shape: linear, log, int, bool, choice), with builder flags for what the page needs: `automate()`
(it becomes a `kp(..)` parameter), `hidden()`, `beats()`. The order of `fields` *is* the
`from_floats` order, so `layout` and the plug-in's field list are the same list.

**What it generates.** A small binary (`cargo run -p ripple-engine --example manifests`, run by
`scripts/build-web.sh`) walks the registry's manifests and writes:

1. `core/devices/generated/<key>.js`: the kind's `code`, `name`, `role`, `layout`, `params`,
   the settings maker (`autoPanOf`: each field held to its range, with its default) and the
   presets. The hand-written `core/devices/<key>.js` keeps only what is not data (its card, any
   picture arithmetic) and spreads the generated kind into `registerDevice`. A device with
   `Card::Grid` needs no hand-written module at all.
2. `ripple-plugin`'s field lists: `Device { kind, title, fields: MANIFEST.fields }` directly, no
   generation needed, because the plug-in is Rust.
3. One generated check replacing the three-way tests: every manifest's fields round-trip through
   its settings struct (`from_floats(to_floats(defaults)) == defaults`, ranges clamp), and the
   generated JS files are up to date (CI fails on a diff, like `cargo fmt --check`).

**Rules carried over.** Codes and keys are saved: never change them. Fields are only appended.
A field's key is the saved JSON key: never rename it. The manifest is `const` data: reading it
costs nothing on the audio thread.

**Order of work in M28.** Move `Field` into the SDK and add `Manifest` and the optional
`KindInfo::manifest` / `InstrumentInfo::manifest`; write the generator and the check; give
Auto Pan a manifest and prove the generated module matches today's by hand; then one device
family at a time, porting each legacy kind into its own file (and onto the context's rate) as it
gets its manifest.
