//! Workspace's device chains as song commands (M29, docs/song.md "Devices"): adding, taking out,
//! moving and copying devices, their settings, racks (chains, zones, pads, macros and their
//! mappings, variations, splits), plug-in entries and slots, Drum Rack pads and returns,
//! instruments in chains. Each command makes every decision core/lite.js made (where a device
//! goes, its id, what an edit takes with it, the track's fields written from its devices), in
//! Rust; what each *kind* of device holds (its settings made valid, its parameters) is the device
//! registry's, which the embedder hands in ([`set_registry`]): the page's registry (whose
//! manifest devices are generated from the engine's manifests) through core/song-devices.js.
//!
//! - `schema`: the registry's data and its questions.
//! - `norm`: a device, a rack, a chain made valid (lite.js deviceOf, chainFix, uidsFix).
//! - `owner`: a track's, a return's or the master's devices read and written back with the
//!   fields written from them (lite.js setTrack, setReturn, setMaster).
//! - `cmd`: the commands.
//! - `inst`: a track's own instrument, its pads, presets, MIDI effects and modulators' targets
//!   (M30 songinst).
//! - `simple`: a small registry for Rust's own tests and benches.

mod cmd;
mod inst;
pub(crate) mod norm;
pub(crate) mod owner;
pub(crate) mod schema;
#[doc(hidden)]
pub mod simple;

pub use cmd::{exec, is_command};
pub use inst::{query, set_instrument};
pub use norm::{flat_devices, kind_of};
pub use owner::{song_master, song_owners, song_returns, Master, Owner, Ret, SongOwners, Who};
pub use schema::{registry, set_registry, Registry, Schema};

/// The engine's numbers (core/lite.js; ripple_engine::chain and racks).
pub const DEVICE_SLOTS: usize = 64;
pub const INSERTS: f64 = 4.0;
pub const RACK_CHAINS: usize = 8;
pub const INST_CHAINS: usize = 16;
pub const MIDI_CHAINS: usize = 16;
pub const DRUM_CHAINS: usize = 128;
pub const DRUM_RETURNS: usize = 6;
pub const MAX_VARIATIONS: usize = 16;
pub const MACROS: usize = 32;
pub const MACRO_MAPS: usize = 64;
pub const DEFAULT_MACROS: f64 = 8.0;
pub const RACK_DEPTH: usize = 3;
pub const KEY_SOURCES: usize = 3;
pub const MAX_TRACKS: f64 = 512.0;
pub const RETURN_LANE: f64 = 4096.0;
pub const MASTER_LANE: f64 = 65535.0;
pub const MAX_RETURNS: usize = 8;
pub const FIRST_PAD: f64 = 36.0;
pub const PADS: usize = 16;
/// A modulator's mappings at most (sound4.js MOD_MAPS; ripple_engine::chain::MACRO_MAPS).
pub const MOD_MAPS: usize = 32;
