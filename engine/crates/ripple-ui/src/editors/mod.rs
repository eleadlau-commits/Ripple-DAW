//! The clip editors in the bottom panel (N3), opened by double-clicking a clip: an audio clip's
//! clip view ([`audio`]) and a MIDI clip's piano roll ([`midi`]). While one is open it takes the
//! device panel's place; Shift+Tab switches between it and the devices, Esc (or its ×) closes it.

pub mod audio;
pub mod clipenv;
pub mod midi;
