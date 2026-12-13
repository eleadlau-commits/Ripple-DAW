//! Workspace's edits as commands, one module per family (docs/song.md, phase 2), each
//! registered by a line in [`crate::command::exec`].

pub mod clips;
pub mod freeze;
pub mod groove;
pub mod place;
pub mod rec;
pub mod returns;
pub mod steps;
pub mod time;
pub mod trackdelay;
