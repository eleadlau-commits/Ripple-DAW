//! The Ripple Device SDK: everything a device is written against, and nothing of the engine
//! that runs it. A device is a [`Unit`] (an audio effect, a MIDI effect, a modulator) or an
//! [`Instrument`], described to a registry by a [`KindInfo`] or an [`InstrumentInfo`]. The
//! engine (`ripple-engine`), the plug-in shell (`ripple-plugin`) and other hosts run the same
//! devices through these types; `ripple-engine` re-exports them where they always were
//! (`chain::Unit`, `instrument::Instrument`, `effects::Clock`, `NoteEvent`, ...).
//!
//! Rules a device keeps (checked by the engine's tests for every registered kind):
//! - Nothing on the audio thread (`process`, `midi`, `set`, `reset`, ...) allocates, frees,
//!   locks or blocks. `make` runs on the control side and sizes everything up front.
//! - The sample rate is read from the context ([`Ctx::sample_rate`], [`MakeCtx::sample_rate`],
//!   [`InstrumentCtx::sample_rate`]), never from a constant.
//! - A device assumes only this SDK and [`dsp`] (`ripple-dsp`), never another device.
//!
//! This crate is depended on by device packs and other apps: add to it, don't change it.
//! See `docs/device-sdk.md`.

pub mod events;
pub mod external;
pub mod field;
pub mod instrument;
pub mod manifest;
pub mod unit;

pub use events::{EventKind, FxClock, NoteEvent, Sample, NOTE_BEND_RANGE};
pub use field::{Field, Param, Saved, Shape};
pub use instrument::{Instrument, InstrumentCtx, InstrumentInfo};
pub use manifest::{Check, Manifest, Preset, RoundTrip, Value};
pub use ripple_dsp as dsp;
pub use ripple_dsp::{Clock, STANDARD_RATE};
pub use unit::{
    clean, key_at, key_of, BenchRow, Ctx, KindInfo, MakeCtx, Memory, Passthrough, Role, Unit,
    FLOATS, KEY_FLOAT, SIDECHAINS,
};
