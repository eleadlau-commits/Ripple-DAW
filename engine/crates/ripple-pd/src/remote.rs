//! Isolated patches: each patch in a process of its own, so a patch (or an object in it) that
//! crashes Pd takes only itself down while the song plays on.
//!
//! This crate knows only the shape of it: a [`Remote`] runs one call into a patch elsewhere
//! (the changed parameters, a MIDI message, a tick) inside the block, and a [`Spawner`] makes one
//! for a patch's text. The desktop app supplies both (`ripple-native`'s `pd_host`: shared memory
//! and a child process); the browser never isolates.
//!
//! Every [`crate::Loaded`] has a [`Cell`], kept (weakly) here, through which the control side
//! moves its patch while it plays: into a process of its own when isolation is turned on, back
//! into this one when it is turned off, or into a fresh process when it crashed and is
//! restarted. The new instance waits in the cell until the audio side's next call takes it,
//! leaving the old one in the cell for the control side to close ([`maintain`]); nothing on the
//! audio side allocates, frees, locks or waits. Across the move the patch starts again from its
//! defaults (its parameters are sent again), as a reloaded patch does.

use crate::{open_local, patch, Midi, Run, BLOCK};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

/// A tick's audio: two planar channels of [`BLOCK`] frames in, and out.
pub type Audio<'a> = (&'a [f32; 2 * BLOCK], &'a mut [f32; 2 * BLOCK]);

/// What a call into a patch elsewhere brings back, besides its sound.
pub enum Reply<'a> {
    /// A MIDI message the patch sent, in order.
    Midi(Midi),
    /// Text it printed.
    Printed(&'a [u8]),
    /// The call made Pd allocate (on the other process's audio thread).
    Allocated,
}

/// A patch running elsewhere. Audio side: `call` must not allocate, lock or block, and must
/// give up within the block.
pub trait Remote: Send {
    /// One call into the patch: `params` changed (index, position 0..1), then `midi` played in,
    /// then a tick of `audio` if given. What it sent and printed comes back through `reply`.
    /// False if no answer came in time, or it has crashed: then nothing happened.
    fn call(
        &mut self,
        params: &[(u8, f32)],
        midi: Option<Midi>,
        audio: Option<Audio<'_>>,
        reply: &mut dyn FnMut(Reply<'_>),
    ) -> bool;
}

/// A patch started elsewhere: its audio half, the flag that says its process ended, and what Pd
/// printed while it loaded.
pub struct Spawned {
    pub remote: Box<dyn Remote>,
    pub crashed: Arc<AtomicBool>,
    pub errors: String,
}

/// Starts a patch (its text) elsewhere (control side).
pub type Spawner = fn(&str) -> Result<Spawned, String>;

fn spawner() -> &'static Mutex<Option<Spawner>> {
    static S: OnceLock<Mutex<Option<Spawner>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn current() -> Option<Spawner> {
    *spawner().lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether patches are isolated now.
pub fn isolated() -> bool {
    current().is_some()
}

/// Starts `text` elsewhere, if patches are isolated.
pub(crate) fn spawn(text: &str) -> Option<Result<Spawned, String>> {
    current().map(|s| s(text))
}

/// Where a loaded patch's moves wait (see the module's notes). Shared by the [`crate::Loaded`]
/// (strongly) and the list here (weakly).
pub struct Cell {
    hash: u64,
    text: Arc<str>,
    /// The instance the patch moves to, until the audio side takes it.
    next: AtomicPtr<Run>,
    /// The instance it moved from, until the control side closes it.
    retired: AtomicPtr<Run>,
    /// Control side only: where it runs (or is moving to), and its process's crash flag.
    state: Mutex<State>,
}

struct State {
    crashed: Option<Arc<AtomicBool>>,
}

impl State {
    fn remote(&self) -> bool {
        self.crashed.is_some()
    }
    fn crashed(&self) -> bool {
        self.crashed
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Acquire))
    }
}

fn cells() -> &'static Mutex<Vec<Weak<Cell>>> {
    static S: OnceLock<Mutex<Vec<Weak<Cell>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn live() -> Vec<Arc<Cell>> {
    let mut v = cells().lock().unwrap_or_else(|e| e.into_inner());
    v.retain(|w| w.strong_count() > 0);
    v.iter().filter_map(Weak::upgrade).collect()
}

impl Cell {
    /// A new patch's cell (control side), kept in the list if it `follows` the isolation
    /// setting.
    pub(crate) fn new(
        hash: u64,
        text: &str,
        crashed: Option<Arc<AtomicBool>>,
        follows: bool,
    ) -> Arc<Cell> {
        let c = Arc::new(Cell {
            hash,
            text: Arc::from(text),
            next: AtomicPtr::new(std::ptr::null_mut()),
            retired: AtomicPtr::new(std::ptr::null_mut()),
            state: Mutex::new(State { crashed }),
        });
        if follows {
            let mut v = cells().lock().unwrap_or_else(|e| e.into_inner());
            v.retain(|w| w.strong_count() > 0);
            v.push(Arc::downgrade(&c));
        }
        c
    }

    /// The instance to move to, if one waits and the last one moved from has been closed.
    /// Audio side: two atomic operations.
    pub(crate) fn take_next(&self) -> Option<Box<Run>> {
        if !self.retired.load(Ordering::Acquire).is_null() {
            return None;
        }
        let p = self.next.swap(std::ptr::null_mut(), Ordering::AcqRel);
        // SAFETY: only `install` puts a pointer here, from `Box::into_raw`, and the swap made
        // it ours alone.
        (!p.is_null()).then(|| unsafe { Box::from_raw(p) })
    }

    /// Leaves the instance moved from for the control side (after `take_next` found the slot
    /// empty: only the control side empties it). Audio side.
    pub(crate) fn retire(&self, old: Box<Run>) {
        self.retired.store(Box::into_raw(old), Ordering::Release);
    }

    /// Puts an instance for the audio side to move to (control side), closing one that waited.
    fn install(&self, run: Run) {
        let old = self
            .next
            .swap(Box::into_raw(Box::new(run)), Ordering::AcqRel);
        if !old.is_null() {
            // SAFETY: from `Box::into_raw`; the swap made it ours.
            drop(unsafe { Box::from_raw(old) });
        }
    }

    /// Closes the instance moved from (control side).
    fn close_retired(&self) {
        let p = self.retired.swap(std::ptr::null_mut(), Ordering::AcqRel);
        if !p.is_null() {
            // SAFETY: from `Box::into_raw` in `retire`; the swap made it ours.
            drop(unsafe { Box::from_raw(p) });
        }
    }

    /// Starts the patch where `isolate` says (control side): the instance and its crash flag.
    fn start(&self, isolate: Option<Spawner>) -> Result<(Run, Option<Arc<AtomicBool>>), String> {
        match isolate {
            Some(s) => s(&self.text).map(|s| (Run::Remote(s.remote), Some(s.crashed))),
            None => open_local(&self.text, &patch::params(&self.text))
                .map(|(l, _)| (Run::Local(l), None))
                .ok_or_else(|| "Pd can't open the patch here".to_string()),
        }
    }

    /// Moves the patch where `isolate` says, if `when` holds for it now (control side).
    fn renew(
        &self,
        isolate: Option<Spawner>,
        when: impl Fn(&State) -> bool,
    ) -> Result<bool, String> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !when(&st) {
            return Ok(false);
        }
        let (run, crashed) = self.start(isolate)?;
        st.crashed = crashed;
        drop(st);
        self.install(run);
        Ok(true)
    }
}

impl Drop for Cell {
    fn drop(&mut self) {
        for slot in [&self.next, &self.retired] {
            let p = slot.swap(std::ptr::null_mut(), Ordering::AcqRel);
            if !p.is_null() {
                // SAFETY: from `Box::into_raw`; nobody else holds the cell now.
                drop(unsafe { Box::from_raw(p) });
            }
        }
    }
}

/// Turns isolation on (with the app's spawner) or off (control side). Every patch loaded now
/// moves while it plays: into a process of its own, or back into this one. Returns what failed
/// (a patch that couldn't move plays on where it was).
pub fn set_isolation(isolate: Option<Spawner>) -> Vec<String> {
    *spawner().lock().unwrap_or_else(|e| e.into_inner()) = isolate;
    maintain();
    let mut failed = Vec::new();
    for c in live() {
        if let Err(e) = c.renew(isolate, |st| st.remote() != isolate.is_some()) {
            failed.push(format!("{:016x}: {e}", c.hash));
        }
    }
    failed
}

/// The patches (by number) whose process crashed, each once (control side). They are bypassed
/// until restarted.
pub fn crashed() -> Vec<u64> {
    let mut out = Vec::new();
    for c in live() {
        let st = c.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.crashed() && !out.contains(&c.hash) {
            out.push(c.hash);
        }
    }
    out
}

/// Restarts every crashed copy of patch `hash` (control side), as isolation is set now: how
/// many, or what failed.
pub fn restart(hash: u64) -> Result<usize, String> {
    maintain();
    let isolate = current();
    let mut n = 0;
    for c in live().into_iter().filter(|c| c.hash == hash) {
        if c.renew(isolate, State::crashed)? {
            n += 1;
        }
    }
    Ok(n)
}

/// Closes the instances patches moved from (control side; the desktop calls it as it collects
/// the engine's garbage).
pub fn maintain() {
    for c in live() {
        c.close_retired();
    }
}

/// The patches loaded now: how many run in this process, and how many elsewhere (tests).
pub fn counts() -> (usize, usize) {
    let mut n = (0, 0);
    for c in live() {
        if c.state.lock().unwrap_or_else(|e| e.into_inner()).remote() {
            n.1 += 1;
        } else {
            n.0 += 1;
        }
    }
    n
}
