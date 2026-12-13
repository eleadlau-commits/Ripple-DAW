# How to add a device

A device (an audio effect, a MIDI effect, a modulator, or an instrument) is **one file in the
engine and one module on the page**, each listed in its registry by **one line**. No shared table,
no big `match`, no edit to `chain.rs`, `lib.rs`, `instrument.rs`, `core/lite.js` or `devices*.js`.
Several people can add devices side by side; the only lines two of them both touch are the two
registry lists, and those merge by keeping both lines.

The reference is **Auto Pan**, which lives this way:

| Where | File | What it holds |
|---|---|---|
| Engine | `engine/crates/ripple-engine/src/kinds/auto_pan.rs` | the DSP, its `Unit`, its `MANIFEST` (every field, parameter, preset, about) and its `KINDS` entry (code, name, floats, maker, bench row) |
| Engine registry | `engine/crates/ripple-engine/src/kinds.rs` | `devices: [auto_pan, ...]` (one line) |
| Page (generated) | `core/devices/generated/autoPan.js` | from the manifest: settings maker, kind (code, layout, parameters), factory presets, check-lite hints, about |
| Page | `core/devices/auto-pan.js` | the card and its picture's arithmetic, spreading the generated module |
| Page registry | `core/devices/index.js` | `import './auto-pan.js';` (one line) |

What you get for free once those two lines are in: the device is in the "+" menu and the browser
(in code order), it saves and loads, undoes, automates (its `params`), maps to rack macros,
modulators, clip envelopes and MIDI, has presets, runs in racks, on returns and the master, in
the browser engine and the desktop app; it is checked for allocations on the audio thread, it
has a bench row and a speed gate, and check-lite adds it from "+" and listens to it.

## The interface (no cost on the audio thread)

The registries are read **on the control side only**: when a device is made
(`chain::make`), when a track's instruments are made (`Builtin::new`), and when the page names a
kind (`Kind::from_index`, `Kind::named`). The audio thread runs what was made exactly as before:

- an effect is a `Box<dyn chain::Unit>`, called once per block (`process`, or `midi` for a MIDI
  effect), the same single virtual call every free-chain device always had;
- an instrument is a `Box<dyn instrument::Instrument>`, called once per stretch of a block
  between events, where the built-in synths are a `match` on `sampler::Kind`
  (`Kind::Unit(i)` is one arm of it). Per-sample code is never behind any indirection: it is
  inside your `process`.

`cargo run --release -p ripple-engine --example bench` showed no difference when Analog, Electric
and Auto Pan moved onto this interface (the before/after table is in the PR that made it).

## 1. The engine: `src/kinds/<name>.rs`

```rust
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 22;
pub const FLOATS: usize = AUTO_PAN_FLOATS;

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "autoPan", FLOATS, Role::Audio, |m| {
    Box::new(AutoPanUnit(AutoPan::at_rate(m.sample_rate)))
})
.bench("Auto Pan (synced square, pushed)", || {
    AutoPanSettings { on: true, amount: 1.0, shape: Shape::Square, push: 0.5, ..Default::default() }
        .to_floats()
        .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct AutoPanUnit(AutoPan);

impl Unit for AutoPanUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = AutoPanSettings::from_floats(&clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
}
```

Then one line in `src/kinds.rs`:

```rust
    devices: [
        auto_pan,
        your_device,
    ],
```

- **`KindInfo::new(code, name, floats, role, make)`**: `name` is the page's `kind` key;
  `floats` how many numbers `set` reads (at most `chain::FLOATS`, 96); `make` builds the unit on
  the control side, so this is where every buffer it will ever need is allocated
  (`MakeCtx::max_block` says how long a block can be, `MakeCtx::sample_rate` the rate it runs
  at: size buffers and work out coefficients from it, never from a constant).
- **`Unit`**: `set(&[f32])` takes new numbers (automation and macros call it too: hold every
  number to its range, never allocate); `process` runs a block in place. Optional: `tail`
  (frames it rings on), `latency` (for delay compensation), `reduction` (a meter),
  `modulation` (a modulator's value, 0..1), `give` (buffers made for it later), `reset`
  (forget what rings: a host's stop or a rate change; by default `midi_reset`).
  `Ctx::sample_rate` is the rate in the block, too.
- **The SDK**: `Unit`, `Ctx`, `KindInfo`, `Instrument`, `InstrumentInfo` live in
  `crates/ripple-device-sdk` and the pure arithmetic (filters, LFOs, smoothing, oversampling,
  FFT) in `crates/ripple-dsp`; the engine re-exports them (`crate::chain`, `crate::instrument`,
  `crate::fx`, ...), so `use crate::chain::...` keeps working. See `docs/device-sdk.md`.
- **Settings as numbers**: a `XxxSettings` struct with `from_floats` / `to_floats` in the
  page's `layout` order, and a round-trip test. Pure arithmetic goes in small tested functions.
- **Options on the kind**: `.bench(what, floats)` gives it a row in the bench and in the speed
  gate; `.modulator()` makes its unit's value drive its mappings like a rack macro (see
  `modulators.rs`); `.memory(Memory { key, make })` for buffers that follow its settings (a
  Hybrid Reverb's impulse response: `kinds::hybrid::MEMORY`).
- **A MIDI effect**: `Role::Midi`, and implement `Unit::midi` (events in place, in time order,
  with `spare`/`scratch` already sized), `midi_active`, `midi_busy`, `midi_reset`.
  A MIDI effect can be a modulator too (`.modulator()`, and `modulator: true` on the page's
  kind, with `maps` in its settings and `kit.mapList` on its card): `kinds/midi_shaper.rs` and
  `core/devices/midi-shaper.js` are the example. The page shows a MIDI module's card among the
  MIDI effects (`midifx-ui.js`).
- **An audio effect that follows notes** (Auto Shift's MIDI sidechain): `.notes()` on its
  `KindInfo`, and `Unit::notes(&mut self, events)` gets the notes reaching its track each block
  before `process` (an instrument track's own, or on an audio track the notes of the track its
  MIDI From names). The page offers the source with `kit.midiFromSelect(t)`.
- **Codes.** Taken: 1..46 (46: MIDI Monitor), 64..76 (69: External Audio Effect), 78..112 (112: the External
  Instrument's holder), 113..119 (the CV set), 120..126 (122..126: Console EQ, Program EQ, FET, Opto and Bus
  Compressor), 127 and 128 (CV Instrument's and CV Triggers' holders). Free: 47 for MIDI effects, 77 and
  129 on for anything. A collision fails
  `kinds::tests::codes_and_names_are_unique` (and the page's `registry.test.js`) as soon as two
  branches meet: take the next free one.

### An instrument

Same file layout, with the instrument in `INSTRUMENTS` (and `KINDS` empty):

```rust
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    code: 14,                // the page's rl_instrument_kind / rl_synth3 kind: a free one (below)
    name: "mySynth",         // the page's instrument kind (native: Msg::Instrument's kind)
    floats: MY_SYNTH_FLOATS, // at most instrument::SYNTH3_FLOATS
    make: |m| Box::new(MySynth::at_rate(m.voices, m.sample_rate)), // InstrumentCtx
}];

impl Instrument for MySynth {
    fn set(&mut self, v: &[f32]) { MySynth::set(self, &MySynthSettings::from_floats(v)) }
    fn note_on(&mut self, pitch: u8, velocity: f32) { ... }
    fn note_off(&mut self, pitch: u8) { ... }
    fn release_all(&mut self) { ... }
    fn active(&self) -> bool { ... }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool { ... } // adds; true if it sounded
    // optional: control (bend, pressure, CCs), reset_controls
}
```

A track's `Builtin` holds a place for each registered instrument; the `Controller` makes one
(voices from `Config::voices`) the first time a track asks for it, by its kind, its settings or
its sample, and sends it ahead (`Command::SetUnitInstrument`), so a track holds only the kinds
it plays and `make` may allocate freely. The page picks it with `rl_instrument_kind(track, code)` (desktop:
`Msg::Instrument { kind: "mySynth" }`) and sends its settings with `rl_synth3(track, code)`
(desktop: `Msg::Synth3`). `analog.rs` and `electric.rs` are the examples. Instrument codes
taken: 0..7 (the built-in kinds and `analog.rs`, `electric.rs`), 8 (`kinds/tension.rs`),
10 (`kinds/granulator.rs`), 12 (`kinds/drum_synth.rs`), 13 (`kinds/modal.rs`), 14 (`kinds/meld.rs`),
15 (`kinds/pd_instrument.rs`), 16 (`kinds/poli.rs`), 17 (`kinds/bass.rs`), 18
(`kinds/external_instrument.rs`), 19 (`kinds/cv_instrument.rs`), 20 (`kinds/cv_triggers.rs`).
Free: 9, 11, 21 and up.

**Its parameters** (what automation, rack macros, clip envelopes and knob surfaces move): put
`KindInfo::instrument_params(code, "mySynthParams", MY_CODE, MY_SYNTH_FLOATS)` in `KINDS` (at
most `instparams::MOST` numbers). Its numbers are the instrument's settings in `from_floats`
order; the page gives the device kind that code and `layout` in the same order, with `params`
naming the ones that move. Whatever automation or a macro moves is laid over the settings the
page sends (`Builtin::set_params`). A `.bench(what, floats)` on it gives the instrument a row:
64 tracks playing a hit every 1/16 (`bench::instrument_rows`, gated at 16 tracks).
`kinds/drum_synth.rs` and `kinds/modal.rs` (the Mallet) are the examples, and an instrument
should always have one (`kinds::tests::every_registered_instrument_has_parameters`). Parameter
holders taken: 96..101 (`instparams.rs`), 102 Analog, 103 Electric, 104 Granulator, 105 Tension,
106 Looplet, 107 Collision, 108 Meld, 109 Patch Instrument, 110 Poli, 111 Bass, 112 External Instrument, 120 Drum Synth, 121 Mallet,
127 CV Instrument, 128 CV Triggers.

An instrument whose settings hold something the control side must prepare (a patch to load)
puts a `.instrument_memory(Memory { .. })` on its holder: the `Controller` makes it off the
audio thread whenever its key changes and hands it over with `Command::SetInstrumentMemory`
(`Instrument::give`); what it lets go of comes back to be freed. `kinds/pd_instrument.rs` is the
example.

### Its manifest (M28)

Everything about a device that is data is written once, as a `const` beside its DSP
([`ripple_device_sdk::Manifest`], `docs/device-sdk.md`), and the kind points at it:

```rust
pub const MANIFEST: Manifest = Manifest {
    code: 22,
    key: "autoPan",                 // the page's saved `kind`: never change
    name: "Auto Pan",
    role: Role::Audio,
    about: "Moves the sound between left and right ...",
    fields: &[                      // from_floats order; only ever added at the end
        Field::flag("on", "On", false),
        Field::linear("amount", "Amount", 0.0, 1.0, 0.5, "%").param("Auto Pan amount"),
        Field::choice("shape", "Shape", &["sine", "triangle", /* ... */], 0),
        Field::log("rate", "Rate", 0.01, 40.0, 1.0, "Hz").param("Auto Pan rate"),
        // ...
    ],
    presets: &[("Eighth Note Pan", &[("beats", Value::Num(0.5)), ("amount", Value::Num(0.8))])],
    check: Check { card: "autopan", heard: &[("amount", Value::Num(1.0)), /* ... */] },
    round_trip: Some(|v| AutoPanSettings::from_floats(v).map(|s| s.to_floats().to_vec()).unwrap_or_default()),
    ..Manifest::NONE
};
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "autoPan", FLOATS, Role::Audio, |m| ..)
    .manifest(&MANIFEST)];
```

An instrument's goes on both its `InstrumentInfo` (`InstrumentInfo::new(..).manifest(&M)` or
`manifest: Some(&M)`) and its parameters' holder (`KindInfo::instrument_params(..).manifest(&M)`),
with the holder's code and `Role::Params`. Then `cargo run -p ripple-engine --example manifests`
(`scripts/build-web.sh` runs it) writes `core/devices/generated/<key>.js`;
`tests/manifests.rs` fails if a module is out of date or the manifest disagrees with the kind
or its settings struct (defaults round-trip, out-of-range numbers come back held to the
field's range).

A field says how the page saves it (`Saved`): `Plain` (numbers held to the range, switches,
choice names), `Truthy` (`v == null ? d : !!v`), `StrictFlag`, `NumericChoice` (saved as its
number, 24 not '24'), `TextChoice` (read as text: 48 finds '48'), `OneOf(&[..])` (one of these
numbers, sent as itself), `Exactly(&[..])` (the same, but a number saved as text is not one),
`Counter` (a press count) and `Computed` (a number the page's own
`floats` works out: a sidechain key, a patch's hash; not saved). `extra` holds saved settings
that are not engine numbers; `saved_order` and `param_order` keep the page's key and parameter
order where it differs from the fields'.

**The legacy kinds** (M29): the 53 kinds `core/lite.js` writes into `DEVICE_KINDS` itself (EQ
to Redux, the MIDI effects, the racks, the modulators, the built-in instruments' parameters'
holders, effects rounds two to four) have manifests in their engine files too. They have no page
module of their own: `core/devices/legacy.js` lists their generated modules by the page's key
(a holder's is generated under its engine name, `synthParams` for `synth`), `core/lite.js`
spreads each kind (`legacyKind`) and makes its settings makers from them (`eqOf` is
`LEGACY.eq.settingsOf`), `core/devices/about.js` takes their paragraphs and
`app/web/lite/presets.js` their factory presets. By hand on purpose: a return's Reverb and Delay
(on and all wet), the Vocoder's tracking range (its top follows its bottom), a Hybrid Reverb's
own impulse response, a MIDI effect's `on` (off when there is none), a Chord's saved list, the
modulators' `maps` and a Shaper's points (and its three presets), the racks' macros and their
page role, and the holders' settings (the instrument's own). `core/tests/legacy-pages.json` is
the snapshot of the hand-written tables; `core/tests/legacy-manifests.test.js` checks the page is
the same.

## 2. The page: `core/devices/<name>.js`

With a manifest, the module spreads its generated kind and adds only what isn't data:

```js
import { registerDevice } from './registry.js';
import generated, { settingsOf } from './generated/autoPan.js';

export const autoPanOf = settingsOf;     // what other modules import
export default registerDevice({ ...generated, card });
```

What the generated module can't say stays by hand beside it: a range that follows another
field (`autoShiftOf`: high above low), saved settings that aren't numbers (a modulator's `maps`,
a Pd patch, a drawn shape's points, an interface channel's name), a `floats(x, ctx, v)` hook,
`paramName`, cards and pictures. Written in full, a module is:

```js
import { registerDevice, kp, num, clamp, pick, LFO_SHAPES } from './registry.js';

export function autoPanOf(x) {            // the saved fields, each held to its range
  return { on: !!x?.on, amount: clamp(num(x?.amount, 0.5), 0, 1), /* ... */ };
}

export default registerDevice({
  key: 'autoPan',                         // the saved `kind`: never rename it
  kind: {
    code: 22, name: 'Auto Pan', role: 'audio', settings: (x) => autoPanOf(x),
    // the engine's numbers in from_floats order; [field, list] sends a choice's index
    layout: ['on', 'amount', ['shape', LFO_SHAPES], 'sync', 'rate', 'beats', 'phase', 'offset', 'push', 'invert'],
    params: [kp('amount', 'Auto Pan amount', 0, 1), kp('rate', 'Auto Pan rate', 0.01, 40, 'Hz', true)],
    // optional floats(x, ctx, v): change the numbers (a sidechain key, a probe, a point list)
  },
  card,                                   // (kit) => (x, live, commit) => element
  check: { card: 'autopan', heard: { amount: 1, sync: false, rate: 0.01 } },
  presets: [['Eighth Note Pan', { beats: 0.5, amount: 0.8 }]],
});
```

Then one line in `core/devices/index.js`: `import './your-device.js';`.

- **`registry.js`** is a leaf module (it imports nothing), so a device module imports only it
  (and `sound4.js`-style leaf helpers), never `core/lite.js`. It has `num`, `clamp`, `share`,
  `pick`, `kp`, `LFO_SHAPES` and `lfoAt`. `core/lite.js` imports `index.js`, so every reader of
  a song (the app, the workers, the node tests, check-lite) knows every device.
- **`kind`** is exactly what `core/lite.js` `DEVICE_KINDS` always held: `role` is `'audio'` (an
  effect or a modulator) or `'midi'`; `settings(x)` makes any saved or hand-written object
  valid; `params` are what automation, macros, clip envelopes, modulators and knob surfaces
  move.
- **`card(kit)`** is called once per devices panel with `kit` (app/web/lite/devices.js
  `cardKit`: `h`, `device`, `fxKit` (number boxes, choices, flags, synced rates, each heard while
  dragging and one undo step when let go), `param`, `scope`, `grid`, `line`, `group`,
  `buttons`, `card`, `on`, `xOfFreq`, `engine`, `L`, ...) and returns the card maker. It only
  uses `kit` and pure functions, so the module loads in node too. Pictures should be the
  engine's arithmetic in pure functions next to the settings maker (`autoPanGains`), tested in
  node. Without a card the device gets the generic one (a knob per parameter).
- **`presets`**: `[name, settings over the defaults]`; they appear in the browser under the
  device and load with Preset > Load (`app/web/lite/presets.js` `FACTORY_DEVICES`).
- **`about`**: one plain paragraph on what the device is for (a module's and an instrument's
  entry both take it). The Help panel (F1) and the card title's hover show it, and
  `core/tests/registry.test.js` fails without it. Then run `node scripts/manual.mjs` to bring
  `docs/manual/device-reference.md` up to date (`app/web/lite/help.test.mjs` checks it).
- **Saved data**: the device saves as `{ id, kind: key, ...settings }` in a track's `devices`.
  Never rename the key or a field; `core/model.js` and `core/bundle.js` are not touched.

### An instrument on the page

An instrument is a module too (`core/devices/tension.js` is the example), registered with
`registerInstrument` and imported by one line in `core/devices/index.js`. With a manifest it is
`registerInstrument({ ...generated, order: 9, presetId: 'fpt', presetTags: '...' })`: the
generated entry has its key, name, code, about, tags, `of`, `floats`, `device` (holder code,
layout, parameters), presets and check. Written in full:

```js
import { registerInstrument, kp } from './registry.js';
import * as TS from '../tension.js';

export default registerInstrument({
  key: 'tension', name: 'Tension',  // the saved instrumentKind and device kind: never rename it
  code: 8,                          // the engine's instrument code (InstrumentInfo::code)
  order: 9,                         // its place in the picker and the browser
  of: (x) => TS.tensionOf(x),       // its settings, every saved value held to its range
  floats: (s) => TS.tensionFloats(s), // the numbers rl_synth3 / Msg::Synth3 send
  device: {                         // its parameters' holder (KindInfo::instrument_params)
    code: 105, layout: TS.TENSION_LAYOUT,
    params: TS.TENSION_PARAMS.map(([f, name, min, max, unit]) => kp(f, name, min, max, unit)),
  },
  tags: 'instrument tension string ...', presetId: 'fpt', presetTags: 'tension string preset',
  // optional: deep: ['amp'] (nested settings a change merges into), media: true (it plays a
  // sample of the song: rl_instrument_sample), card(kit), presets: [[name, settings]]
});
```

From that entry the picker, the "+" menu of a rack's chain, the browser (with its presets),
Preset > Save and Load, the track's settings field (saved, merged, undone), the instrument device
in racks, hot-swap, the engine messages (`engine.js`, `render.js`, `song.js`, `mixwasm.js`, the
desktop's `Msg::Instrument`/`Msg::Synth3`), the song's media and automation all follow.
`app/web/lite/instruments.test.mjs` renders every registered instrument: its default chord must
peak under full scale and it must have parameters laid out as its numbers. A module's
`card(kit)` gets `devices.js` `cardKit()` with devices4.js's `kitFor` (number boxes bound to the
track's settings: heard while dragging, one undo step when let go, right-click automates) and
`head` (the card's Save button), and returns `(t) => element`.

## 3. The checks that cover it without being edited

| Check | How a new device is in it |
|---|---|
| `kinds::tests`, `chain::tests` | unique codes and names, makes, float counts, instruments' sizes |
| `tests/realtime_safety.rs` `every_registered_device_never_allocates` | every registered kind on instrument tracks playing notes, numbers changing every few blocks of odd sizes, every registered instrument in turn: zero allocator calls in `process` |
| `tests/benchmark.rs` `sixteen_tracks_of_each_registered_device_leave_headroom` | 16 tracks of each kind with a `.bench(...)` row under 60% of the audio thread |
| `cargo run --release -p ripple-engine --example bench -- devices` | 64 tracks of each, mean and worst |
| `core/tests/registry.test.js` | unique codes, menus in code order, a registered kind works as a built-in one |
| `app/web/lite/presets.test.mjs` | every module's presets round-trip and load |
| `scripts/check-lite.cjs` | every audio module comes in from "+", shows its card (`check.card`), changes a kick loop's level by more than 3 dB with `check.heard`, and goes |

Add your own as well: the DSP's unit tests next to it, a round-trip test of `from_floats`, a
realtime-safety test of its own when its settings need particular values to reach all its code
(as `effects_round_three_never_allocate` does), and node tests of its pure page functions.

Before handing over: run the bench on `main` and on your branch, interleaved (the machine is
shared), and put the numbers in the PR.

## Patches (Pure Data devices: `engine/crates/ripple-pd`, `kinds/pd_*.rs`, `core/devices/pd-*.js`)

Three kinds run a Pure Data patch inside the engine, as Max for Live's devices do: **Patch
Effect** (`pdEffect`, audio code 95), **Patch MIDI Effect** (`pdMidi`, MIDI code 39) and **Patch
Instrument** (`pdInstrument`, instrument code 15, parameters' holder 109). `ripple-pd` builds
libpd (vendored, BSD: `THIRD_PARTY.md`) as a multi-instance library; each device holds its own
Pd instance.

- **The patch.** Audio comes in through `[adc~ 1 2]` and goes out through `[dac~ 1 2]`; notes
  and controllers through `[notein]`, `[ctlin]`, `[bendin]`, `[touchin]`, `[polytouchin]` and out
  through `[noteout]`, `[ctlout]`, `[bendout]`, .... Each `[r param-NAME]` is a parameter (at
  most 16, in the order they appear): `p1..p16` on the device, 0..1, automatable, mappable to
  macros and modulatable as any device's. A comment `param NAME MIN MAX [DEFAULT [UNIT]]` gives
  its range (the default 0..1); the receiver gets MIN + position × (MAX − MIN). Externals are
  not loaded (one folder per project, no outside references); Pd's own objects and the `extra`
  ones (`bob~`, `bonk~`, `fiddle~`, `sigmund~`, ...) are there. **Abstractions** travel with the
  patch (`patch.files: { 'name.pd': text }`): `[name args]` loads the `name.pd` its patch
  carries, with its own `$0` and arguments. The engine is given the patch's text followed by
  each file (NUL-separated, `patchSource`, `ripple_pd::patch::split`), and that is what its
  number is the hash of, so editing an abstraction reloads the patch. A loader of Pd's
  (`csrc/ripple_pd.c carried_loader`) answers an unknown object from the loading instance's own
  files, before any folder. Load… takes several `.pd` files at once (the patch and what it
  uses); the desktop app writes them beside the patch in `Patches/` and reads back any that the
  patch uses from there.
- **Where it lives.** The song carries every patch's text (`patch: { name, text }`); in the
  desktop app the project's `Patches/` folder mirrors them (on Save and Edit in Pd), and the
  card's **Edit in Pd** opens the file in whatever opens `.pd` files. When the window comes back
  to the front (or on **Reload**) edited patches are read back as one undo step, each parameter
  keeping its position by name (`app/web/lite/pd-card.js`).
- **Editing in the app** (both builds). The card's **Patch** view draws the patch as boxes and
  wires; **Edit patch** opens it over the page (`pd-view.js`): retype a box, set a number box,
  add an object, message, number box or comment, wire an outlet to an inlet, move or delete,
  and go into subpatches and carried abstractions. Each change is one undo step. The text is
  read and written as Pd 0.56 does (`pd-patchtext.js`): numbers as `%g` of a 32-bit float, Pd's
  escapes, wires in Pd's order, and a retyped box moved to the end of its canvas with its wires
  made again, as Pd's editor does. `ripple-pd`'s `edit_tests.rs` makes the same edits with Pd's
  own editor (`csrc/ripple_pd_edit.c`, native tests only) and checks the text is the same
  (`app/web/lite/fixtures/pd-edits.json`).
- **The engine.** The page names a patch by its FNV-1a hash in four 16-bit numbers
  (`patch0..patch3`); the desktop sends each patch's text first (`Msg::Pdpatch`). Loading and
  parsing happen on the control side (`chain::Memory`, `Command::SetInstrumentMemory`); the audio
  thread only runs 64-frame Pd ticks and passes parameters and MIDI through preallocated buffers.
  The effect is 64 frames late (reported as its latency); Pd's timing inside a patch is
  64-frame grained. Making a Pd instance renumbers the others, so instances are pooled and never
  freed. The pool grows ahead (8 more whenever fewer than 2 are free) and growing never stops a
  patch: the tables Pd moves while it makes an instance are copied and the old ones kept until
  no tick can be reading them (`csrc/ripple_memory.c`, `src/pool.rs`).
- **The browser** plays patches too: libpd built for `wasm32-wasi` as a module of its own
  (`app/web/ripple_pd.wasm`, `scripts/build-pd-wasm.sh`, run by `build-web.sh`; it needs clang,
  `wasm-ld`, wasi-libc and compiler-rt's wasm32 builtins). `ripple-pd`'s calls into Pd are the
  engine module's imports, which `app/web/lite/pd-bridge.js` forwards to the Pd module, copying
  what the pointers point at (a tick's samples, the MIDI out) between the two memories with no
  garbage. The page fetches and compiles it the first time a song needs a patch, holding its
  messages to the engine until it is there (`pd-web.js`); offline renders get a Pd of their own
  (`render.js engineFor`). Without the module (not built, or it failed) patches pass through
  and the card says so.
- **The console.** What a patch prints as it plays (`[print]`, Pd's errors) goes through a
  lock-free ring per patch (`src/console.rs`), and every tick in which the patch made Pd allocate
  on the audio thread is counted (message-rate objects such as `[list]`, `[pipe]` and `[text]`
  do; Ripple can't prevent it, as Max can't). The card's **Console** view shows the loading
  errors and the printed text, and a ⚠ by the name warns when the patch allocates; the
  **Parameters** view lists each receiver with its range, default and value now.
- **The library.** `app/web/patches/` holds Ripple's own patches (CC0): eight effects
  (Granular Delay, Ping-Pong Delay, Ring Modulator, Bit Crusher, Auto-Wah, Chorus, Comb
  Resonator, Chaos Filter), four MIDI effects (Arpeggiator, Chord, Humanize, LFO to CC) and
  three instruments (Karplus-Strong String, FM Bell, Drone Pad). `node scripts/pd-library.mjs`
  writes them into `core/devices/pd-library.js`, from which they are the devices' presets and
  the card's **Library** menu.
- **Tests.** `ripple-pd`'s own (`src/tests.rs`: loading, parameters, MIDI, the factory patches
  in `core/devices/pd-patch.js`, threads, the pool growing while eight patches play without a
  silent tick, the console, each library patch loading and sounding, and the library's renders
  as the shared fixture `app/web/lite/fixtures/pd-probe.f32`), `tests/patches.rs` (a gain
  automated to 0 is silent; the instrument and MIDI effect play), `realtime_safety.rs`
  `patches_never_allocate` (Pd's allocator counted too) and `patches_play_on_while_the_pool_grows`,
  bench rows for 16 patch instances, `app/web/lite/pd.test.mjs` (the browser's Pd renders the
  library as the fixture within 1e-6, a Patch Effect plays in the engine and in the worklet,
  the library module is current), `app/web/lite/pd-card.test.mjs` (the folder and file round
  trip) and check-lite (a Patch Effect heard in the browser, its views and Library menu).

## The audio interface's own channels (`ripple_engine::external`, `ripple_native::external`)

The **External Audio Effect** (`externalFx`, audio code 69) and the **External Instrument**
(`externalInstrument`, instrument code 18, holder 112) reach the interface's inputs and outputs
and its MIDI outputs, as Live's devices of the same names; any device can, the same way (the CV
devices write DC to an output pair).

- **In a device.** `ctx.io` (an instrument: `Instrument::block(io)`, called before each block's
  first stretch) says where the block falls on the interface's clock: `io.frame` (the engine
  frame of its first sample) and `io.on` (on an interface at all: false in the browser, offline
  renders and exports). `io.write(channel, &block)` **adds** a block to an output channel
  (0-based: a pair is `2k`, `2k + 1`), `io.read(channel, &mut block)` reads an input channel
  (false and silence until it has arrived), `io.midi(offset, port, bytes, len)` queues MIDI for
  the output whose name has key `external::port_key(name)`. Nothing allocates or locks: the bus
  is rings of atomics indexed by engine frame, made once when an interface opens.
- **Live only.** A device that reads inputs returns true from `Unit::live_only` (or
  `Instrument::live_only`): its track then always runs inside the callback (never a block ahead)
  and runs while the transport is stopped, as a monitored input does. One that only writes may
  run ahead; its frames are kept until their callback takes them.
- **The callback's end** (`ripple_native::external::Interface`, in `audio::OutputCallback`):
  before the engine plays a callback the input channels devices asked for go onto the bus at the
  callback's frames; after, what devices sent is added to each output channel. A thread
  (`MidiSender`) sends queued MIDI as its frame is heard (the audio clock and the output latency).
- **Meters and pings.** A device's settings carry a key (`external::key_of` its device's `uid`,
  unique across the song, where ids are unique only within a track; the page's `keyOf` gives the
  same); `Bus::meter(key)` keeps its peaks and its last ping, which the
  desktop status lists (`external.meters`). The page asks for a ping with the `externalping`
  message (`Bus::ask_ping`); the effect sends a 63-frame m-sequence and finds its echo by
  cross-correlation, the instrument plays a note and times its attack. The page saves the round
  trip as the device's `latency`, which delay compensation counts on.
- **Renders with hardware** (Export, Freeze, Flatten). A song whose render hears the interface
  (`core/lite.js` `hearsInterface`: an External device on, or CV In, CV Clock In or CV Utility
  reading an input; `rendersHardware` for the lanes rendered) can't be rendered offline. The
  desktop app builds its engine as for any export (`OfflineBuild::realtime`) and hands it to the
  audio callback (`external::begin_render`, one slot of atomics): each callback, once the inputs
  are in and before the live engine plays, it plays the same frames on the live engine's clock
  (`Engine::set_clock`), so its devices send and hear with the callback, and delay compensation
  lines the hardware up (`export::render_realtime`, with progress and a cancel flag; the page's
  `render` message with `realtime`, and `rendercancel`). A device that meets its meter takes
  the ping asked last as seen, so the render's devices never re-run the live device's ping. The
  browser refuses (`L.HARDWARE_REFUSAL`; `canFreeze`/`freezeRefusal` with `desktop: false`).
- **Tests.** `tests/sim_external.rs` (the effect's ping on the simulated interface with a cable
  through outboard gear, to the frame, and a click through the hardware cancelling its inverted
  dry copy under delay compensation; the instrument's ping against a simulated synth and its
  notes on their frames; a real-time render recording the hardware on the click's frame where
  offline passes it dry, Cancel, and no interface), `realtime_safety.rs` `external_devices_never_allocate`, the engine's
  unit tests (`external.rs`, `kinds/external_*.rs`) and `app/web/lite/external.test.mjs`.

## The CV set and MIDI Monitor (`kinds/cv_*.rs`, `kinds/midi_monitor.rs`, `core/devices/cv-*.js`)

Max for Live's CV Tools, for a DC-coupled interface: **CV Utility** (113), **CV LFO** (114),
**CV Shaper** (115), **CV Envelope Follower** (116), **CV In** (117), **CV Clock In** (118) and
**CV Clock Out** (119) are audio-role modulators; **CV Instrument** (instrument 19, holder 127)
and **CV Triggers** (instrument 20, holder 128) play notes out as voltages; **MIDI Monitor** (MIDI
code 46) lists what reaches it.

- **Volts.** A sample of 1.0 is 10 V (`cv_io::VOLTS_FULL_SCALE`); channels are numbered from 1 on
  the page and in the floats (0: none), and `cv_io::send` / `cv_io::receive` (the one adapter to
  `Io::write` / `Io::read`) take one off. A device writing CV adds into the channel as any device
  does; it runs every block while it has a channel (`Unit::always`, so a silent track's CV keeps
  going), and while it hears an input, as a live effect (`Unit::live_only`).
- **Modulators.** Each also moves what it is mapped to (as the LFO and Shaper do), so in the
  browser, with no interface, they still modulate. CV In turns an input into a modulation.
- **CV Instrument.** Mono, last note; pitch at `volts_per_octave` per octave from `zero_note`,
  glide, gate (a gap between notes unless legato), a mod output (velocity, mod wheel, pressure,
  an ADSR or bend). **Calibrate** steps the pitch output through whole volts −2..+8, hears the
  oscillator at `cal_in` (rising zero crossings), fits log2 Hz against volts (least squares,
  residuals in cents by a parabola through the nearest three points) and the page stores `a`,
  `b` and the eleven residuals in the song; notes then go out on that curve.
- **The board.** Readings for the cards (volts, the clock's tempo and pulses, calibration
  progress, the Monitor's list) go through a lock-free board of atomics (`cv_io`, 32 slots of
  256 words): the page gives each device that shows one a slot by its song-unique `uid`
  (`cv-card.js` `boardSlot`, the last float; CV Instrument keeps its slot in its settings and
  claims it with `claimSlot`) and reads it with `engine.cvBoard(slot)` (worklet `cvboard`, desktop `cvboards`).
- **Clock.** Clock Out sends 1..48 PPQN pulses from the song's position, a reset pulse at the
  start and a run gate; Clock In measures pulses and, with Follow on, sets the song's tempo.
- **Tests.** `ripple-native/tests/sim_cv.rs` (DC within 0.1 % through the simulated interface,
  24 PPQN at 120 bpm, the instrument's pitch and gate), `cv_instrument` unit tests (the fit of a
  known curve within a cent), `realtime_safety.rs` `cv_set_and_midi_monitor_never_allocate`,
  `core/tests/cv.test.js`, and check-lite (a CV LFO's channel, MIDI Monitor's list, the
  instruments' channels).
- **Not yet.** A CV Instrument or CV Triggers inside an Instrument Rack gets no interface
  channels (racks don't pass `Instrument::block`); calibration has been tested only against a
  simulated oscillator, not on hardware.

## Not yet

- The fixed devices of the old chain (`eq`, `comp`, `saturator`, `gate`, `utility`, and the
  round-one effects) keep their cards in `devices.js` and their kinds in `core/lite.js`. Their
  engine sides are files of their own since M28 (`kinds/eq.rs` .. `kinds/redux.rs`, with the
  MIDI effects `kinds/midi_*.rs`, the racks, the modulators and the instruments' parameters'
  holders); the page's can move to modules of their own one by one, as Auto Pan's did.
- The cards of the instruments made before the registry (Synth to Tension) stay in
  `app/web/lite/` (`devices.js` `INSTRUMENT_CARDS` names each by its key); a new instrument brings
  its card in its module.
