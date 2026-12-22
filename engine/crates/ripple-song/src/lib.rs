//! Ripple's song in Rust: the ripple/2 format shared by Flowstate and Workspace, its commands
//! and exact undo. Phase 1 of moving the song logic out of the page (docs/song.md): the format
//! is read and written byte for byte as core/model.js, core/bundle.js, core/tidy.js and
//! core/lite.js do (differential tests in core/tests/song-rs.test.js), except that nothing a
//! newer app wrote is ever dropped.
//!
//! ```
//! use ripple_song::{json, Song};
//! let mut song = Song::new_song("Demo", 1_765_000_000_000.0, 1);
//! let clip = song.apply(&json::parse(r#"{"cmd":"addClip","lane":0,"at":2,"media":"m-1","seconds":3}"#).unwrap()).unwrap();
//! assert_eq!(song.items().len(), 1);
//! song.undo();
//! assert!(song.items().is_empty());
//! song.redo();
//! assert_eq!(song.items()[0].get("id"), clip.get("id"));
//! ```

pub mod json;

pub mod automation;
pub mod autoparams;
pub mod cmd;
pub mod command;
pub mod devices;
pub mod fdlibm;
pub mod format;
pub mod frozen;
pub mod groove;
pub mod js;
pub mod lite;
pub mod model;
pub mod session;
pub mod song;
pub mod takes;
pub mod tempo;
pub mod time;
pub mod tracks;

pub use format::{OpenError, APPS, FORMAT, READS};
pub use json::{Obj, Value};
pub use song::{Clock, Error, Song, Step, UNDO_LIMIT};
