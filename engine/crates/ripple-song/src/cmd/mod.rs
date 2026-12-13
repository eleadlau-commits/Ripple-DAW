//! Commands by family (M29: lite.js's edits ported one family at a time). Each family's `exec`
//! answers the commands it knows (None: not one of its own); `command::exec` asks them in turn.

pub mod groove;
