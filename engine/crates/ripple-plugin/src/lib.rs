//! **ripple-plugin**: one wrapper that exports any of the engine's registry kinds
//! (`ripple_engine::kinds`) as a VST3 and a CLAP plug-in, from one library.
//!
//! A plug-in ([`spec::PluginInfo`]) is one or more registry kinds in series. Each kind's fields
//! (its settings' numbers, in the order its `Unit::set` reads them, the page's `layout`) become
//! the plug-in's parameters ([`spec::Field`]); its state is the devices' settings as JSON, as
//! the page saves them ([`state`]). The devices are made on the control side (VST3's
//! `setupProcessing`, CLAP's `activate`) and run on the audio thread exactly as the engine runs
//! them; nothing in `process` allocates, frees, locks or blocks. A device switched off keeps
//! the plug-in's latency the same (a delay stands in for it), so hosts' delay compensation
//! never moves.
//!
//! A plug-in crate is a `cdylib` with its [`spec::PluginInfo`]s and one line:
//!
//! ```ignore
//! ripple_plugin::export!(&[&SPECTRAL]);
//! ```
//!
//! which gives the library VST3's `GetPluginFactory` (and its module entry points) and CLAP's
//! `clap_entry`. The same file is laid out as a `.vst3` bundle and copied as a `.clap`
//! (`docs/plugin.md`).

pub mod clap;
pub mod core;
pub mod spec;
pub mod state;
pub mod vst3;

pub use ::vst3 as vst3_sys;
pub use clap_sys;

/// Exports these plug-ins (`&'static [&'static PluginInfo]`) from the library: VST3's
/// `GetPluginFactory` and module entry points, and CLAP's `clap_entry`.
#[macro_export]
macro_rules! export {
    ($plugins:expr) => {
        const _: () = {
            use $crate::clap_sys::entry::clap_plugin_entry;
            use $crate::clap_sys::version::CLAP_VERSION;
            use std::ffi::{c_char, c_void};

            const EXPORTED: &'static [&'static $crate::spec::PluginInfo] = $plugins;

            #[no_mangle]
            extern "system" fn GetPluginFactory(
            ) -> *mut $crate::vst3_sys::Steinberg::IPluginFactory {
                $crate::vst3::factory(EXPORTED)
            }

            #[cfg(target_os = "windows")]
            #[no_mangle]
            extern "system" fn InitDll() -> bool {
                true
            }
            #[cfg(target_os = "windows")]
            #[no_mangle]
            extern "system" fn ExitDll() -> bool {
                true
            }
            #[cfg(target_os = "macos")]
            #[no_mangle]
            extern "system" fn BundleEntry(_bundle: *mut c_void) -> bool {
                true
            }
            #[cfg(target_os = "macos")]
            #[no_mangle]
            extern "system" fn BundleExit() -> bool {
                true
            }
            #[cfg(target_os = "linux")]
            #[no_mangle]
            extern "system" fn ModuleEntry(_library: *mut c_void) -> bool {
                true
            }
            #[cfg(target_os = "linux")]
            #[no_mangle]
            extern "system" fn ModuleExit() -> bool {
                true
            }

            unsafe extern "C" fn clap_init(_path: *const c_char) -> bool {
                $crate::clap::init(EXPORTED)
            }
            unsafe extern "C" fn clap_deinit() {}
            unsafe extern "C" fn clap_factory(id: *const c_char) -> *const c_void {
                $crate::clap::get_factory(EXPORTED, id)
            }

            #[no_mangle]
            #[allow(non_upper_case_globals)]
            pub static clap_entry: clap_plugin_entry = clap_plugin_entry {
                clap_version: CLAP_VERSION,
                init: Some(clap_init),
                deinit: Some(clap_deinit),
                get_factory: Some(clap_factory),
            };
        };
    };
}
