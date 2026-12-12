//! Isolated Pd patches on the desktop ("Isolate patches"): each patch in a child process of its
//! own, so a patch that crashes Pd takes only itself down. The patch is bypassed (its input
//! passes on; a patch instrument is silent), the page shows a card with Restart, and the song
//! plays on. This is `ripple_pd::remote`'s [`Spawner`](ripple_pd::remote::Spawner) for the app.
//!
//! The latency is the same as in the app: 64 frames. A patch's tick runs inside the block, as
//! it does in the app: the engine's [`ripple_pd::Stream`] (or `Voice`, or a MIDI patch's ticks)
//! still asks for each 64 frames as they fall due, and the tick crosses to the child and back
//! through shared memory as a sandboxed plug-in's block does (`ripple_vst3::sandbox`):
//!
//! - The audio side writes the parameters that changed, a MIDI message and the tick's input
//!   into the shared block, bumps the job number, wakes the child if it sleeps (one system
//!   call, no lock) and spins until the child answers or a deadline passes
//!   ([`ripple_vst3::sandbox::call_limit`]: within the audio callback's share, its own 2.3 ms
//!   between callbacks, and patient when nothing plays live, as in an export). A call without an
//!   answer bypasses the tick; while the child is still on an old job (stuck) every call does so
//!   at once, without waiting.
//! - The child spins briefly after each job for the next ([`ripple_vst3::sandbox::CHILD_SPIN`]),
//!   then sleeps on the job number; its loop is an audio thread (`sandbox::audio_thread`).
//! - The patch's text goes over the child's standard input once, at the start; what Pd printed
//!   while it loaded comes back on its standard output. The output closing is how the app hears
//!   a crash (a hung child is bypassed by the deadlines without being "crashed").
//!
//! The child is the app itself run with `--pdhost` (the desktop's `main` hands that to
//! [`child_main`]); tests use the `ripple-pdhost` binary ([`set_program`]).

use ripple_pd::remote::{Audio, Remote, Reply, Spawned};
use ripple_pd::{Loaded, Midi, BLOCK, MAX_PARAMS};
use ripple_vst3::sandbox::{call_limit, clock_ns, from_hex, shm, to_hex, wake};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

const MAGIC: u32 = 0x5250_4448; // "RPDH"
/// MIDI messages one call brings back at most.
pub const MIDI_OUT: usize = 256;
/// Bytes of printed text one call brings back at most (the rest comes with the next).
pub const PRINTED: usize = 256;
/// How long a call waits on its own: a tick's length and a millisecond.
const OWN_NS: u64 = 1_000_000 + BLOCK as u64 * 1_000_000_000 / ripple_engine::SAMPLE_RATE as u64;

/// The shared header: atomics, as two processes read and write it.
#[repr(C)]
struct Head {
    magic: AtomicU32,
    /// The app's job number (bumped per call) and the child's answer (the job it finished).
    job: AtomicU32,
    done: AtomicU32,
    /// The child is asleep on `job` (the app then wakes it).
    sleeping: AtomicU32,
    /// The job: parameters changed, a MIDI message (0 or 1), a tick (0 or 1).
    params: AtomicU32,
    midi: AtomicU32,
    tick: AtomicU32,
    /// The answer: MIDI messages sent, bytes printed, and whether the call made Pd allocate.
    sent: AtomicU32,
    printed: AtomicU32,
    allocated: AtomicU32,
}

/// The shared block: the header, then what one call carries each way. Everything past the
/// header is written by one side while the other waits for the job number.
#[repr(C)]
struct Wire {
    head: Head,
    params: [(u32, f32); MAX_PARAMS],
    midi: [i32; 4],
    input: [f32; 2 * BLOCK],
    output: [f32; 2 * BLOCK],
    sent: [[i32; 4]; MIDI_OUT],
    printed: [u8; PRINTED],
}

/// The shared block mapped in this process, and the wake-up.
struct Link {
    map: shm::Mapping,
    wake: wake::Waker,
}

// SAFETY: what both sides touch at once is atomic; the rest is written by one side while the
// other waits for the job number (see the module's notes).
unsafe impl Send for Link {}
unsafe impl Sync for Link {}

impl Link {
    fn len() -> usize {
        std::mem::size_of::<Wire>().div_ceil(4096) * 4096
    }

    fn head(&self) -> &Head {
        // SAFETY: the mapping holds a Wire, aligned to a page; Head is all atomics.
        unsafe { &(*(self.map.ptr() as *const Wire)).head }
    }

    /// The parts past the header.
    ///
    /// # Safety
    /// Only by the side whose turn it is (see the module's notes).
    #[allow(clippy::mut_from_ref)]
    unsafe fn wire(&self) -> &mut Wire {
        &mut *(self.map.ptr() as *mut Wire)
    }
}

// ---- The app's side ----

type Program = (PathBuf, Vec<String>);

fn program() -> &'static Mutex<Option<Program>> {
    static P: OnceLock<Mutex<Option<Program>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// Sets the program (and the arguments before the child's own) an isolated patch runs in.
pub fn set_program(exe: PathBuf, args: Vec<String>) {
    *program().lock().unwrap_or_else(|e| e.into_inner()) = Some((exe, args));
}

fn program_now() -> Result<Program, String> {
    if let Some(p) = program().lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Ok(p);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok((exe, vec!["--pdhost".into()]))
}

/// Children alive, by patch number (for [`kill`]).
#[allow(clippy::type_complexity)]
fn children() -> &'static Mutex<Vec<(u64, Weak<Mutex<Child>>)>> {
    static C: OnceLock<Mutex<Vec<(u64, Weak<Mutex<Child>>)>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Kills every isolated copy of patch `hash`, as a crash would (tests): how many.
pub fn kill(hash: u64) -> usize {
    let mut v = children().lock().unwrap_or_else(|e| e.into_inner());
    v.retain(|(_, w)| w.strong_count() > 0);
    let mut n = 0;
    for (_, c) in v.iter().filter(|(h, _)| *h == hash) {
        if let Some(c) = c.upgrade() {
            if let Ok(mut c) = c.lock() {
                if c.kill().is_ok() {
                    let _ = c.wait();
                    n += 1;
                }
            }
        }
    }
    n
}

/// An isolated patch's audio half (owned by its `Loaded`, on the audio thread), with its child.
struct PdRemote {
    link: Link,
    job: u32,
    crashed: Arc<AtomicBool>,
    child: Arc<Mutex<Child>>,
    input: ChildStdin,
}

impl Remote for PdRemote {
    fn call(
        &mut self,
        params: &[(u8, f32)],
        midi: Option<Midi>,
        audio: Option<Audio<'_>>,
        reply: &mut dyn FnMut(Reply<'_>),
    ) -> bool {
        let h = self.link.head();
        // Gone, or still on the last job (stuck): bypassed at once.
        if self.crashed.load(Ordering::Relaxed) || h.done.load(Ordering::Acquire) != self.job {
            return false;
        }
        // SAFETY: the child doesn't touch the block between its answer and the next job.
        let w = unsafe { self.link.wire() };
        let np = params.len().min(MAX_PARAMS);
        for (slot, &(i, v)) in w.params.iter_mut().zip(&params[..np]) {
            *slot = (i as u32, v);
        }
        h.params.store(np as u32, Ordering::Relaxed);
        if let Some(m) = midi {
            let (k, c, a, b) = m.raw();
            w.midi = [k, c, a, b];
        }
        h.midi.store(midi.is_some() as u32, Ordering::Relaxed);
        let tick = audio.is_some();
        if let Some((input, _)) = &audio {
            w.input.copy_from_slice(&input[..]);
        }
        h.tick.store(tick as u32, Ordering::Relaxed);
        self.job = self.job.wrapping_add(1);
        h.job.store(self.job, Ordering::SeqCst);
        if h.sleeping.load(Ordering::SeqCst) != 0 {
            self.link.wake.wake(&h.job);
        }
        // Asked again as it waits: a tick rendered ahead that the next callback catches waits
        // no longer than that callback's share (the callback waits for it).
        let began = clock_ns();
        let mut spins = 0u32;
        while h.done.load(Ordering::Acquire) != self.job {
            std::hint::spin_loop();
            spins = spins.wrapping_add(1);
            if spins.is_multiple_of(256) {
                let now = clock_ns();
                if now > call_limit(began, OWN_NS) || self.crashed.load(Ordering::Relaxed) {
                    return false;
                }
                // The child may need this core ([`ripple_vst3::sandbox::YIELD_AFTER_NS`]).
                if now - began > ripple_vst3::sandbox::YIELD_AFTER_NS {
                    std::thread::yield_now();
                }
            }
        }
        // SAFETY: the child has answered this job and waits for the next.
        let w = unsafe { self.link.wire() };
        if let Some((_, output)) = audio {
            output.copy_from_slice(&w.output);
        }
        let ns = (h.sent.load(Ordering::Relaxed) as usize).min(MIDI_OUT);
        for e in &w.sent[..ns] {
            reply(Reply::Midi(Midi::from_raw(e[0], e[1], e[2], e[3])));
        }
        let np = (h.printed.load(Ordering::Relaxed) as usize).min(PRINTED);
        if np > 0 {
            reply(Reply::Printed(&w.printed[..np]));
        }
        if h.allocated.load(Ordering::Relaxed) != 0 {
            reply(Reply::Allocated);
        }
        true
    }
}

impl Drop for PdRemote {
    fn drop(&mut self) {
        let _ = writeln!(self.input, "quit");
        let _ = self.input.flush();
        if let Ok(mut c) = self.child.lock() {
            let until = Instant::now() + Duration::from_millis(300);
            while Instant::now() < until {
                if let Ok(Some(_)) = c.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

static NEXT: AtomicU32 = AtomicU32::new(0);

/// Starts a patch in a child process of its own (control side): `ripple_pd::remote`'s spawner.
pub fn spawn(text: &str) -> Result<Spawned, String> {
    let name = format!(
        "ripple-pd-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let map =
        shm::Mapping::create(&name, Link::len()).map_err(|e| format!("shared memory: {e}"))?;
    let wake = wake::Waker::create(&name).map_err(|e| format!("signal: {e}"))?;
    let link = Link { map, wake };
    link.head().magic.store(MAGIC, Ordering::Release);
    let (exe, pre) = program_now()?;
    let mut child = Command::new(exe)
        .args(pre)
        .arg(&name)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("couldn't start the patch's process: {e}"))?;
    let mut input = child.stdin.take().ok_or("no pipe")?;
    let output = child.stdout.take().ok_or("no pipe")?;
    let crashed = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    {
        let crashed = crashed.clone();
        std::thread::Builder::new()
            .name("ripple-pd-reader".into())
            .spawn(move || {
                for line in BufReader::new(output).lines() {
                    let Ok(line) = line else { break };
                    let _ = tx.send(line);
                }
                // Its output closed: it ended (a crash, unless the app closed it).
                crashed.store(true, Ordering::SeqCst);
            })
            .map_err(|e| e.to_string())?;
    }
    let child = Arc::new(Mutex::new(child));
    let mut remote = PdRemote {
        link,
        job: 0,
        crashed: crashed.clone(),
        child: child.clone(),
        input: {
            writeln!(input, "load {}", to_hex(text.as_bytes())).map_err(|e| e.to_string())?;
            input.flush().map_err(|e| e.to_string())?;
            input
        },
    };
    let answer = rx.recv_timeout(Duration::from_secs(10)).ok();
    let errors = match answer.as_deref().and_then(|a| a.strip_prefix("ok ")) {
        Some(hex) => String::from_utf8_lossy(&from_hex(hex).unwrap_or_default()).into_owned(),
        None => {
            remote.crashed.store(true, Ordering::SeqCst);
            return Err(match answer {
                Some(a) => a.trim_start_matches("fail ").to_string(),
                None => "the patch's process didn't start".into(),
            });
        }
    };
    remote.job = remote.link.head().done.load(Ordering::Acquire);
    let mut v = children().lock().unwrap_or_else(|e| e.into_inner());
    v.retain(|(_, w)| w.strong_count() > 0);
    v.push((ripple_pd::patch::hash(text), Arc::downgrade(&child)));
    Ok(Spawned {
        remote: Box::new(remote),
        crashed,
        errors,
    })
}

/// Turns "Isolate patches" on or off (control side): every patch loaded now moves while it
/// plays. What failed to move, by patch.
pub fn set_isolated(on: bool) -> Vec<String> {
    ripple_pd::remote::set_isolation(on.then_some(spawn as ripple_pd::remote::Spawner))
}

// ---- The child's side ----

/// An isolated patch's process: `args` is the shared block's name. Reads `load <hex text>` on
/// its standard input, answers `ok <hex errors>` (or `fail <why>`), then runs calls as they
/// come until its input closes or says `quit`. Never returns.
pub fn child_main(args: &[String]) -> ! {
    let say = |line: &str| {
        let mut o = std::io::stdout().lock();
        let _ = writeln!(o, "{line}");
        let _ = o.flush();
    };
    let mut first = String::new();
    let _ = std::io::stdin().read_line(&mut first);
    let first = first.trim_end();
    let fail = |why: &str| -> ! {
        say(&format!("fail {}", why.replace('\n', " ")));
        std::process::exit(2)
    };
    let Some(name) = args.first() else {
        fail("no shared memory named")
    };
    let link = match (
        shm::Mapping::open(name, Link::len()),
        wake::Waker::open(name),
    ) {
        (Ok(map), Ok(wake)) => Link { map, wake },
        (Err(e), _) | (_, Err(e)) => fail(&format!("shared memory: {e}")),
    };
    if link.head().magic.load(Ordering::Acquire) != MAGIC {
        fail("the shared memory isn't the app's");
    }
    let text = first
        .strip_prefix("load ")
        .and_then(from_hex)
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    let Some(text) = text else { fail("no patch") };
    let Some(mut patch) = Loaded::load_here(&text) else {
        fail("Pd couldn't open the patch")
    };
    say(&format!("ok {}", to_hex(patch.errors().as_bytes())));
    // Its input closing (the app gone or done with it) ends it.
    std::thread::spawn(|| {
        for l in std::io::stdin().lines() {
            if !matches!(l.as_deref(), Ok(l) if l != "quit") {
                break;
            }
        }
        std::process::exit(0);
    });
    // An audio thread, as the app's own (MMCSS on Windows) and with denormals flushed.
    ripple_vst3::sandbox::audio_thread();
    let h = link.head();
    // The last job answered: the app's first job comes after it (perhaps already, before
    // this line runs).
    let mut last = h.done.load(Ordering::Acquire);
    loop {
        let job = wait_job(&link, last);
        last = job;
        // SAFETY: the app wrote this job and waits for the answer.
        let w = unsafe { link.wire() };
        let allocating = patch.console().allocating();
        let np = (h.params.load(Ordering::Relaxed) as usize).min(MAX_PARAMS);
        for &(i, v) in &w.params[..np] {
            patch.set_param(i as usize, v);
        }
        if h.midi.load(Ordering::Relaxed) != 0 {
            let [k, c, a, b] = w.midi;
            patch.midi_in(Midi::from_raw(k, c, a, b));
        }
        if h.tick.load(Ordering::Relaxed) != 0 {
            patch.tick(&w.input, &mut w.output);
        }
        let mut ns = 0;
        patch.midi_out(|m| {
            if ns < MIDI_OUT {
                let (k, c, a, b) = m.raw();
                w.sent[ns] = [k, c, a, b];
                ns += 1;
            }
        });
        h.sent.store(ns as u32, Ordering::Relaxed);
        let printed = patch.console().take_into(&mut w.printed);
        h.printed.store(printed as u32, Ordering::Relaxed);
        h.allocated.store(
            (patch.console().allocating() != allocating) as u32,
            Ordering::Relaxed,
        );
        h.done.store(job, Ordering::Release);
    }
}

/// Waits for a job after `last`: spinning a little while (the next tick is close), then asleep
/// until the app wakes it.
fn wait_job(link: &Link, last: u32) -> u32 {
    let h = link.head();
    ripple_vst3::sandbox::wait_for_job(&h.job, &h.sleeping, None, &link.wake, last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_fits_its_pages_and_a_call_waits_a_tick_and_a_millisecond() {
        assert!(Link::len() >= std::mem::size_of::<Wire>());
        assert_eq!(Link::len() % 4096, 0);
        assert_eq!(OWN_NS, 1_000_000 + 1_333_333);
    }
}
