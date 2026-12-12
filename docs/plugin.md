# Ripple's plug-ins

Ripple's devices also run in other hosts, as VST3 and CLAP plug-ins, through one wrapper:
**`engine/crates/ripple-plugin`**. It exports any registry kind (`docs/devices.md`) as a
plug-in, from one library that is both a `.vst3` and a `.clap`. A plug-in is one or more kinds in
series, and its DSP is the engine's own, so it sounds exactly as the device does in Ripple.

| Plug-in | Crate | What is in it |
|---|---|---|
| **Ripple Spectral** | `engine/crates/ripple-plugin-spectral` | Spectral Resonator into Spectral Time (codes 28 and 29), each with its own On switch |
| **Ripple Stems** | `engine/crates/ripple-plugin-stems` | Demucs v4 stem separation through ONNX Runtime, as an ARA 2 VST3 plug-in (below; not made by the wrapper) |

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
scripts/bundle-plugins.sh        # release; dist/plugins/Ripple Spectral.vst3 and .clap, Ripple Stems.vst3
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

## Ripple Stems

Stem separation with **Demucs v4** (htdemucs, Meta, MIT licence) through **ONNX Runtime**
(Microsoft, MIT licence), in `engine/crates/ripple-plugin-stems`. One pipeline (`demucs.rs`,
`dsp.rs`: the page's `demucs.js` and `spectral.js` in Rust, step for step, so the stems are the
same everywhere) serves three ways in:

- **An ARA 2 VST3 plug-in** (`src/ara.rs`; factory `com.ripple.stems`). A host that speaks ARA
  (Ripple's own, Studio One, Cubase, Logic, REAPER and others) hands it whole clips. When it may
  read a recording it reads all of it through the host's audio reader and separates it on a
  thread of its own, telling the host the analysis' progress and its end. As a playback renderer
  it plays its clips at the song's position (stretched when a clip's durations differ): the
  recording itself until its stems are ready, then the sum of its stems through four levels,
  **Vocals, Drums, Bass and Other** (its parameters, -70 dB to +6 dB, the bottom being Off, eased
  over each block). Pulling one down to Off takes that part out of the clip; soloing is three at
  Off. Its `process` only reads what the analysis made, and never allocates, frees, locks or
  blocks. Its state is the four levels as JSON; its ARA archive holds nothing (the stems are
  made again when a song opens). Without ARA it passes its input through.
- **An offline render-stems pass** (`src/offline.rs`, the `ripple-stems` program) for when no
  host speaks ARA: `ripple-stems song.wav [--out folder] [--best] [--model file]` writes
  `song (Drums).wav`, `(Bass)`, `(Other)` and `(Vocals)`, 48 kHz 32-bit float.
- **Separate to Stems in the desktop app** (`src/jobs.rs`, routed by `ripple-desktop`'s
  `/stems`; the page's side is `app/web/lite/stems-native.js`): the app separates the clip's
  recording itself, on every core but one, instead of ONNX Runtime Web in the page's worker. The
  browser keeps ONNX Runtime Web.

**The stems add up to the recording.** Demucs's never quite do; what they miss is shared out
among them in proportion to each one's loudness around each moment (`share_residual`, and
`shareResidual` in the page), so muting none of them gives back the clip.

**What is downloaded.** ONNX Runtime's library is Microsoft's own build (1.31.1), loaded at run
time from beside the plug-in's binary (inside the `.vst3` bundle) or beside
`ripple-workspace.exe`; `scripts/onnxruntime.sh` puts it there for the bundles and the release,
checked against its SHA-256, with its licence. Nothing is downloaded while building. The model
(`htdemucs-v1.onnx`, 174 MB, the release `models-v1`, the same file and SHA-256 as the page's)
is downloaded the first time it is needed (by the app after asking, as in the browser; by the
plug-in when a host first hands it a clip), with the system's `curl`, checked, and kept in
`%LOCALAPPDATA%\Ripple Workspace\Models`, which the app and the plug-in share.
`RIPPLE_STEMS_MODEL` and `ORT_DYLIB_PATH` point elsewhere.

| Test | What it shows |
|---|---|
| `ripple-plugin-stems` unit tests | the FFT, STFT, inverse STFT, `_spec`/`_ispec` and `apply_model` (split and shifts) against PyTorch's and Demucs's own (the page's fixture); the resampler; the residual shared so the stems add up; cancelling; WAV in and out; downloads checked and kept only whole |
| `tests/separate.rs` | 10 s of a mix through ONNX Runtime (a tiny stand-in model with Demucs's inputs and outputs): each stem is its share, and **the four add up to the mix within -60 dB**. With `RIPPLE_STEMS_FULL=1`, Demucs itself on the same 10 s: within -60 dB, the bass line in Bass and the bursts in Drums |
| `tests/hosted.rs` | **`ripple-vst3` hosts it through ARA**: the factory, a document with a clip, the analysis in the background, the clip played as its stems (the sum is the recording; Vocals off is the rest), the parameters, state and archive; and the engine playing the analysed stems through `Command::SetPlugin` with **no allocator calls** |
| `tests/offline.rs` | the desktop's jobs (progress, the stems handed back once, cancel) and `ripple-stems` writing four WAVs that add up |
| CI "Stems" job | the full-model test, with the model and ONNX Runtime cached between runs |

## Not yet

- **Its own window.** No plug-in has an editor yet: hosts show their own controls for the
  parameters (every setting is one).
- **Sample rates other than 48 kHz** (Ripple's one rate): the devices run at the host's rate as
  they are, so their times and pitches are right only at 48 kHz.
- **Spectral Blur** (code 71, W6) joins Ripple Spectral when it is in the registry.
- **Ripple Stems as CLAP**: CLAP has no ARA-like access to whole clips yet, so Stems is VST3
  only; its offline pass (`ripple-stems`) covers other hosts.
- **CLAP's `reset`** clears the wrapper's delays; the devices themselves keep ringing out (the
  engine's `Unit` has no reset yet).
