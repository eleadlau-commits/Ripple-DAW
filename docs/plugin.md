# Ripple's plug-ins

Ripple's devices also run in other hosts, as VST3 and CLAP plug-ins, through one wrapper:
**`engine/crates/ripple-plugin`**. It exports any registry kind (`docs/devices.md`) as a
plug-in, from one library that is both a `.vst3` and a `.clap`. A plug-in is one or more kinds in
series, and its DSP is the engine's own, so it sounds exactly as the device does in Ripple.

| Plug-in | Crate | What is in it |
|---|---|---|
| **Ripple Spectral** | `engine/crates/ripple-plugin-spectral` | Spectral Resonator into Spectral Time (codes 28 and 29), each with its own On switch |

## What the wrapper does

- **Parameters.** Each kind's fields (its settings' numbers, in the order its `Unit::set` reads
  them: the page's `layout`) are the plug-in's parameters, with the page's ranges and defaults
  (`spec::Field`: linear, log, whole numbers, switches, choices; text with units both ways). A
  parameter's id is its device's place and its field's (`device << 8 | field`), so ids stay the
  same as long as fields are only ever added at the end. With more than one device, names start
  with the device's title ("Resonator Decay"). VST3 hosts move them 0..1 (a log field evenly in
  ratio); CLAP hosts in the field's own units.
- **State** is the devices' settings as JSON, each device as the page saves it in a track's
  `devices` (without its `id`):
  `{"format":"ripple-plugin","version":1,"devices":[{"kind":"spectralResonator","on":true,"pitch":48,...},...]}`.
  Loading holds every value to its field, gives missing fields their defaults, and refuses
  anything that isn't such a state (nothing changes).
- **Processing.** The devices are made on the control side (VST3 `setupProcessing`, CLAP
  `activate`) with the host's longest block; `process` reads the block's parameter changes into
  a list made beforehand, sorts them by frame, and runs the devices between them (so automation
  lands on its frame), in pieces no longer than the longest block. Nothing in `process` (or
  CLAP's `flush`) allocates, frees, locks or blocks: the tests count allocator calls.
- **Latency** is the sum of the devices' latencies when on, and never changes: a device
  switched off is replaced by a delay of its latency, so hosts' delay compensation never moves.
  The tail is what the devices say, block by block.
- **Transport.** The host's tempo, position and play state reach the devices' clock (synced
  delays, retriggered freezes).
- **Ports.** One stereo input and one stereo output (in place or not), 32-bit float.
- **VST3:** a single-component effect (the audio half is its own edit controller), with
  `IPluginFactory2`'s sub-categories. **CLAP:** `params`, `state`, `audio-ports`, `latency` and
  `tail`.

## A new plug-in

A crate `engine/crates/ripple-plugin-<name>` with `crate-type = ["cdylib", "rlib"]`, its
`PluginInfo`, and one line:

```rust
pub static SPECTRAL: PluginInfo = PluginInfo {
    name: c"Ripple Spectral",
    clap_id: c"com.ripple.spectral",       // never changes
    vst3_cid: *b"RippleSpectral01",        // never changes
    description: c"...",
    version: c"0.1.0",
    clap_features: &[c"audio-effect", c"stereo", c"filter", c"delay"],
    vst3_categories: c"Fx|Filter|Delay",
    devices: &[Device { kind: "spectralResonator", title: "Resonator", fields: RESONATOR }, ...],
};
pub const PLUGINS: &[&PluginInfo] = &[&SPECTRAL];
ripple_plugin::export!(PLUGINS);
```

Give each device's fields in its layout order. Its test reads `core/lite.js` and checks the keys
against the page's `layout` and the count against the kind's `floats`. Add the crate to
`scripts/bundle-plugins.sh`. Adding a device to a released plug-in means putting it after the
others, so the ids already saved in hosts' projects still mean the same parameters. Spectral
Blur (code 71) joins Ripple Spectral this way once it is in the registry.

## Building and installing

```sh
scripts/bundle-plugins.sh        # release; dist/plugins/Ripple Spectral.vst3 and .clap
```

Copy the `.vst3` folder into the system's VST3 folder (Windows: `C:\Program Files\Common
Files\VST3`) and the `.clap` into its CLAP folder (Windows: `C:\Program Files\Common Files\CLAP`).

## Tests

| Test | What it shows |
|---|---|
| `ripple-plugin` unit tests | fields' normal values, text both ways (value → text → value → the same text), ids, state JSON |
| `ripple-plugin-spectral/tests/hosted.rs` | Ripple's own VST3 host (`ripple-vst3`) loads the built bundle, lists its parameters, takes and gives back its state, refuses garbage, and renders **bit-equal** to the engine's Spectral Resonator and Spectral Time (at the hop phase the device starts at: `spectral.rs` staggers each new device's frames); the same file's `clap_entry` |
| `ripple-plugin-spectral/tests/vst3.rs` | the VST3 component made from its factory: sample-accurate parameter points, the transport, in place and out of place, and **no allocator calls** in `process` |
| `ripple-plugin-spectral/tests/clap.rs` | the CLAP plug-in driven as clap-validator drives one: descriptor, ports, parameters and their text, state saved and loaded in small pieces and reproduced, other namespaces ignored, input left alone, **no allocator calls** in `process` or `flush` |
| CI "Plug-ins" job | builds the bundles and runs **clap-validator** (free-audio) on the `.clap` |

## Not yet

- **Its own window.** No plug-in has an editor yet: hosts show their own controls for the
  parameters (every setting is one).
- **Sample rates other than 48 kHz** (Ripple's one rate): the devices run at the host's rate as
  they are, so their times and pitches are right only at 48 kHz.
- **Spectral Blur** (code 71, W6) joins Ripple Spectral when it is in the registry.
- **Ripple Stems** (Demucs through ONNX Runtime, as an ARA 2 plug-in): a later PR.
- **CLAP's `reset`** clears the wrapper's delays; the devices themselves keep ringing out (the
  engine's `Unit` has no reset yet).
