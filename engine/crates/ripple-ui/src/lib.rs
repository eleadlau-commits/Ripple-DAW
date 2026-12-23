//! Ripple Workspace's native UI: one egui app (on wgpu) for the desktop
//! (`ripple-workspace-native`, DX12 on Windows) and the browser (wasm32, WebGPU or WebGL2).
//!
//! It talks only to ripple-song (commands, queries, the op log: docs/song.md "The API a native
//! client uses") and to the engine through [`bridge::EngineBridge`] (ripple-bridge). Every widget draws with
//! one set of design tokens ([`tokens`]) and has an AccessKit name, so the tests
//! (`tests/ui.rs`, egui_kittest) find controls the way a screen reader does.

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod ara;
pub mod arrange;
pub mod audio_prefs;
pub mod audio_setup;
pub mod automation;
#[cfg(not(target_arch = "wasm32"))]
pub mod bench;
pub mod brand;
pub mod bridge;
pub mod browser;
pub mod clips;
pub mod commands;
pub mod devices;
pub mod editors;
pub mod export;
pub mod firstrun;
pub mod freeze;
pub mod help;
#[cfg(not(target_arch = "wasm32"))]
pub mod icon;
pub mod import;
pub mod knob;
pub mod link;
pub mod make;
pub mod meter;
pub mod midifile;
pub mod midimap;
pub mod mirror;
pub mod mixer;
pub mod open;
pub mod prefs;
pub mod recbin;
pub mod record;
pub mod safety;
#[cfg(not(target_arch = "wasm32"))]
pub mod selftest;
pub mod session;
pub mod settings;
pub mod surfaces;
pub mod tokens;
pub mod tools;
pub mod trackfx;
pub mod transport;
#[cfg(target_arch = "wasm32")]
mod web;
pub mod widgets;
pub mod windows;

pub use app::{App, Workspace};
