//! **Ripple Stems**: stem separation with Demucs v4 (htdemucs, Meta, MIT licence) through ONNX
//! Runtime (Microsoft, MIT licence), in three forms that share one pipeline:
//!
//! - an **ARA 2 VST3 plug-in** ([`ara`]): a host hands it whole clips; it separates each
//!   recording in the background and plays the clips back as a remix of their drums, bass,
//!   other and vocals, each with its own level;
//! - an **offline render-stems pass** ([`offline`], and the `ripple-stems` program) for when no
//!   host speaks ARA: a WAV in, four WAVs out;
//! - the desktop app's **Separate to Stems** ([`jobs`]): the page asks the app to separate a
//!   clip's recording and takes back its four stems, instead of running ONNX Runtime Web;
//! - the native app's **Convert to MIDI** ([`tomidi`]: melody and drums, Ripple's own DSP;
//!   [`basicpitch`]: harmony, Basic Pitch through the same ONNX Runtime), as the page's.
//!
//! The pipeline ([`demucs`], [`dsp`]) is the page's (`app/web/lite/demucs.js`, `spectral.js`),
//! step for step, so a song's stems are the same in the browser and on the desktop; the network
//! runs in ONNX Runtime ([`runtime`]). The stems always add up to the recording: what Demucs
//! misses is shared out among them ([`demucs::share_residual`]).

pub mod ara;
pub mod basicpitch;
pub mod demucs;
pub mod dsp;
pub mod jobs;
pub mod offline;
pub mod runtime;
pub mod tomidi;
pub mod wav;
