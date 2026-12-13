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
- coefficients are worked out when the settings change (`set`), not per block: per block, from
  a runtime `fs`, the compiler can sink a library `exp` into the per-frame branches that pick
  between two coefficients (Drum Buss ran 13% slower so; M28 performance referee). A ring sized
  for the rate is indexed as a slice of exactly its length (`&mut ring[..=mask]`, every index
  masked), so its reads need no bounds checks, as a fixed-size array's didn't;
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

## One manifest per device (M28)

A device's parameters used to be written three times: its settings struct in Rust
(`from_floats` order), its page module (`layout`, `params`, the settings maker's ranges and
defaults) and, for plug-ins, `ripple-plugin`'s `Field`s. Now the Rust manifest is the only one.

**In the SDK** (additions only):

- `field::Field` (moved from `ripple-plugin`, which re-exports it): key (the saved JSON key),
  host name, min, max, default, unit, `Shape` (`Linear`, `Log`, `Int`, `Bool`, `Choice`), and for
  the page `param` (`.param("Auto Pan amount")`, with `.param_range`, `.param_unit`,
  `.param_log` where the page's `kp(..)` differs from the field) and `saved` (`Saved`: how the
  page reads the saved value, or `Computed` for a number its `floats` works out). The old
  constructors (`linear`, `log`, `int`, `flag`, `choice`) are unchanged; `.with_unit(u)` gives a
  whole number its unit.
- `manifest::Manifest { code, key, name, role, about, tags, fields, extra, saved_order,
  param_order, presets, check: Check { card, heard }, round_trip }`, written
  `Manifest { .., ..Manifest::NONE }` so later fields need no edits; `Value` (`Num`, `Flag`,
  `Name`) for presets and checks. `Manifest::problems()` checks it as data.
- `KindInfo::manifest(&M)` (a `const fn` option) and `InstrumentInfo::manifest` (a field, with
  `InstrumentInfo::new(..)` and `.manifest(&M)` for new code). Both default to none.

**In the engine.** `ripple_engine::manifests` walks the registry's manifests and makes the
page's modules; `cargo run -p ripple-engine --example manifests` writes them to
`core/devices/generated/<key>.js` (`--check` only compares), and `scripts/build-web.sh` runs it.
`tests/manifests.rs` is the one generated check: each manifest agrees with its kind (code, key,
role, no more fields than numbers; an instrument's with its holder's), its settings struct reads
the fields as they are (`round_trip`: the defaults come back as they went, a number past a
field's range comes back held to it) and every generated module on disk is up to date (CI fails
on a stale one, like `cargo fmt --check`).

**On the page.** A generated module exports `LISTS` (choices), `RANGES`, `settingsOf`, `layout`,
`params`, `presets`, `check`, an instrument's `floatsOf`, and a default entry for
`registerDevice` / `registerInstrument`. The hand-written module spreads it and keeps its card,
picture arithmetic and whatever rule isn't data (docs/devices.md). `core/tests/device-pages.json`
is a snapshot of every one of these devices as the hand-written modules had them (kinds,
layouts, parameters, presets, about, defaults, and the settings made of 50+ probe inputs per
device, key order included), and `core/tests/device-manifests.test.js` checks the generated ones
give exactly the same.

**In plug-ins.** `ripple_plugin::spec::Device::of(&MANIFEST)` makes a plug-in device from a
manifest (its kind, name and fields); its state writes saved settings only, numeric choices as
numbers (`ripple-plugin/tests/manifests.rs` makes one of every registry device). Ripple Spectral
takes its two devices' fields from their manifests too, with `on` starting on
(`spec::switched_on`).

**Which devices.** Every kind in the registry (`tests/manifests.rs` checks it) and every
registered instrument. The 53 legacy kinds (M29) have no page module of their own: their
generated modules are listed by `core/devices/legacy.js` and spread by `core/lite.js`
(docs/devices.md); `core/tests/legacy-pages.json` is their snapshot from before and
`core/tests/legacy-manifests.test.js` the check. Thirteen of them (the modulators LFO and
Envelope Follower, round three's and round four's effects) round-trip through their settings
structs.

**By hand on purpose**, with the reason in a comment: a range that follows another field
(Auto Shift's, Re-Enveloper's and Spectral Blur's high band; Drum Synth's defaults that follow
its voice), settings that aren't numbers (modulators' `maps`, Pd patches, drawn points,
interface channels and their names, a sample's media), Bass's `legato` (missing reads on, `null`
off), and the instruments whose numbers the page works out (Patch Instrument, External
Instrument). MIDI Shaper and CV Shaper have no `round_trip`: the page's `floats` puts the drawn
points between their fields, so their layout is not their struct's order.

**Rules carried over.** Codes and keys are saved: never change them. Fields are only appended.
A field's key is the saved JSON key: never rename it. The manifest is `const` data: reading it
costs nothing on the audio thread.
