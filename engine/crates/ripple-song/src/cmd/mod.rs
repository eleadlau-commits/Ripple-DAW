//! Command families moved out of the page (M29: docs/song.md, "Phase 2"). Each module is one
//! family of edits with its own `exec` (registered in command.rs by one line) and labels.

pub mod clips;
pub mod time;
