//! ripple-song as a small WebAssembly module of its own (app/web/ripple_song.wasm), apart from
//! the audio engine's: plain C exports, JSON in and out through one buffer, no imports. The page
//! (phase 2) and Flowstate load it through core/song-wasm.js.
//!
//! Text goes in by `song_alloc(len)` + writing the bytes there; whatever a call answers (a
//! command's result, an error, a saved file) is left in the out buffer (`song_out_ptr`,
//! `song_out_len`) until the next call.

use std::cell::RefCell;

use ripple_song::{json, Clock, Song, Value};

thread_local! {
    static SONGS: RefCell<Vec<Option<Song>>> = const { RefCell::new(Vec::new()) };
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn answer(s: &str) {
    OUT.with(|o| {
        let mut o = o.borrow_mut();
        o.clear();
        o.extend_from_slice(s.as_bytes());
    });
}

/// The text the caller wrote at `ptr` (from song_alloc), taken back.
///
/// # Safety
/// `ptr`/`len` must come from `song_alloc(len)` and hold UTF-8 the caller wrote.
unsafe fn take_text(ptr: *mut u8, len: usize) -> String {
    if ptr.is_null() || len == 0 {
        return String::new();
    }
    let v = Vec::from_raw_parts(ptr, len, len);
    String::from_utf8(v).unwrap_or_default()
}

fn with_song<R>(h: u32, f: impl FnOnce(&mut Song) -> R) -> Option<R> {
    SONGS.with(|s| {
        s.borrow_mut()
            .get_mut(h.wrapping_sub(1) as usize)
            .and_then(|x| x.as_mut())
            .map(f)
    })
}

fn keep(song: Song) -> u32 {
    SONGS.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(i) = s.iter().position(Option::is_none) {
            s[i] = Some(song);
            i as u32 + 1
        } else {
            s.push(Some(song));
            s.len() as u32
        }
    })
}

/// Room for `len` bytes of text; the next call that takes text owns it.
#[no_mangle]
pub extern "C" fn song_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

#[no_mangle]
pub extern "C" fn song_out_ptr() -> *const u8 {
    OUT.with(|o| o.borrow().as_ptr())
}

#[no_mangle]
pub extern "C" fn song_out_len() -> usize {
    OUT.with(|o| o.borrow().len())
}

/// A new song titled by the text at ptr (song.js newSong). Its handle (never 0).
///
/// # Safety
/// See `take_text`.
#[no_mangle]
pub unsafe extern "C" fn song_new(ptr: *mut u8, len: usize, now: f64, seed: u32) -> u32 {
    let title = take_text(ptr, len);
    let mut s = Song::new_song(&title, now, seed);
    s.set_clock(Clock::Fixed(now));
    keep(s)
}

/// Opens a .ripple file's text (`seed`, `counter`: new ids' generator). Its handle, or 0 with the reason (for people) in the out buffer.
///
/// # Safety
/// See `take_text`.
#[no_mangle]
pub unsafe extern "C" fn song_open(
    ptr: *mut u8,
    len: usize,
    now: f64,
    seed: u32,
    counter: u32,
) -> u32 {
    let text = take_text(ptr, len);
    let mut ids = ripple_song::js::Ids::new(seed);
    ids.counter = counter;
    match Song::open_with(&text, now, ids) {
        Ok(mut s) => {
            s.set_clock(Clock::Fixed(now));
            keep(s)
        }
        Err(e) => {
            answer(&e.to_string());
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn song_close(h: u32) {
    SONGS.with(|s| {
        if let Some(x) = s.borrow_mut().get_mut(h.wrapping_sub(1) as usize) {
            *x = None;
        }
    });
}

/// The time commands are stamped with (ms; Date.now()).
#[no_mangle]
pub extern "C" fn song_set_now(h: u32, now: f64) {
    with_song(h, |s| s.set_clock(Clock::Fixed(now)));
}

/// Seeds new ids' random part and counter (tests that compare with model.js newId).
#[no_mangle]
pub extern "C" fn song_seed(h: u32, seed: u32, counter: u32) {
    with_song(h, |s| s.seed_ids(seed, counter));
}

/// Runs a command (JSON at ptr). 1 with its result (JSON) in the out buffer, or 0 with why.
///
/// # Safety
/// See `take_text`.
#[no_mangle]
pub unsafe extern "C" fn song_apply(h: u32, ptr: *mut u8, len: usize) -> u32 {
    let text = take_text(ptr, len);
    match with_song(h, |s| s.apply_json(&text)) {
        Some(Ok(v)) => {
            answer(&v.to_json());
            1
        }
        Some(Err(e)) => {
            answer(&e.0);
            0
        }
        None => {
            answer("no such song");
            0
        }
    }
}

/// Reads part of the song (JSON query at ptr: { target, path }). 1 with the value (JSON) in the
/// out buffer ("undefined" when there is none), or 0 with why.
///
/// # Safety
/// See `take_text`.
#[no_mangle]
pub unsafe extern "C" fn song_read(h: u32, ptr: *mut u8, len: usize) -> u32 {
    let text = take_text(ptr, len);
    let q = match json::parse(&text) {
        Ok(q) => q,
        Err(e) => {
            answer(&e.0);
            return 0;
        }
    };
    match with_song(h, |s| s.read(&q)) {
        Some(Ok(v)) => {
            answer(&v.map(|v| v.to_json()).unwrap_or_else(|| "undefined".into()));
            1
        }
        Some(Err(e)) => {
            answer(&e.0);
            0
        }
        None => {
            answer("no such song");
            0
        }
    }
}

fn step(h: u32, undo: bool) -> u32 {
    match with_song(h, |s| if undo { s.undo() } else { s.redo() }) {
        Some(Some(label)) => {
            answer(&Value::from(label).to_json());
            1
        }
        _ => 0,
    }
}

/// Takes the last step back: 1 with its label (JSON) in the out buffer, 0 with none.
#[no_mangle]
pub extern "C" fn song_undo(h: u32) -> u32 {
    step(h, true)
}

/// Makes the last undone step again.
#[no_mangle]
pub extern "C" fn song_redo(h: u32) -> u32 {
    step(h, false)
}

/// Starts one undo step that the next commands join (a live knob turn), named by the text at ptr.
///
/// # Safety
/// See `take_text`.
#[no_mangle]
pub unsafe extern "C" fn song_begin(h: u32, ptr: *mut u8, len: usize) {
    let label = take_text(ptr, len);
    with_song(h, |s| s.begin_step(&label));
}

/// Ends the step song_begin started: 1 if it became an undo step (it changed something).
#[no_mangle]
pub extern "C" fn song_end(h: u32) -> u32 {
    with_song(h, |s| s.end_step()).unwrap_or(false) as u32
}

/// Takes back and drops the step song_begin started (a change the page refused).
#[no_mangle]
pub extern "C" fn song_abort(h: u32) -> u32 {
    with_song(h, |s| s.abort_step()).unwrap_or(false) as u32
}

/// Runs a command (JSON at ptr) that makes no undo step (song_apply's answers).
///
/// # Safety
/// See `take_text`.
#[no_mangle]
pub unsafe extern "C" fn song_apply_quiet(h: u32, ptr: *mut u8, len: usize) -> u32 {
    let text = take_text(ptr, len);
    let cmd = match json::parse(&text) {
        Ok(c) => c,
        Err(e) => {
            answer(&format!("not JSON: {}", e.0));
            return 0;
        }
    };
    match with_song(h, |s| s.apply_quiet(&cmd)) {
        Some(Ok(v)) => {
            answer(&v.to_json());
            1
        }
        Some(Err(e)) => {
            answer(&e.0);
            0
        }
        None => {
            answer("no such song");
            0
        }
    }
}

/// Forgets the undo history.
#[no_mangle]
pub extern "C" fn song_clear_history(h: u32) {
    with_song(h, |s| s.clear_history());
}

/// Whether the song notes the ops it applies (song_changes).
#[no_mangle]
pub extern "C" fn song_log(h: u32, on: u32) {
    with_song(h, |s| s.set_logging(on != 0));
}

/// The ops applied since last asked (JSON list, Op::to_value), in the out buffer.
#[no_mangle]
pub extern "C" fn song_changes(h: u32) -> u32 {
    match with_song(h, |s| s.take_log()) {
        Some(ops) => {
            answer(&Value::Arr(ops.iter().map(|o| o.to_value()).collect()).to_json());
            1
        }
        None => 0,
    }
}

/// The song's files (JSON, in the out buffer), taken out of it: the page keeps them.
#[no_mangle]
pub extern "C" fn song_take_files(h: u32) -> u32 {
    match with_song(h, |s| s.take_files()) {
        Some(f) => {
            answer(&f.to_json());
            1
        }
        None => 0,
    }
}

/// The song as a .ripple file with the files given (JSON text at ptr), in the out buffer.
///
/// # Safety
/// See `take_text`.
#[no_mangle]
pub unsafe extern "C" fn song_save_files(h: u32, saved: f64, ptr: *mut u8, len: usize) -> u32 {
    let files = take_text(ptr, len);
    match with_song(h, |s| {
        s.save_with_files(saved, if files.is_empty() { "{}" } else { &files })
    }) {
        Some(t) => {
            answer(&t);
            1
        }
        None => 0,
    }
}

/// How many steps undo and redo hold: undo × 65536 + redo.
#[no_mangle]
pub extern "C" fn song_history(h: u32) -> u32 {
    with_song(h, |s| {
        (s.undo_labels().len() as u32) << 16 | s.redo_labels().len() as u32
    })
    .unwrap_or(0)
}

/// The song as a .ripple file, in the out buffer.
#[no_mangle]
pub extern "C" fn song_save(h: u32, saved: f64) -> u32 {
    match with_song(h, |s| s.save(saved)) {
        Some(t) => {
            answer(&t);
            1
        }
        None => 0,
    }
}

/// `{ room, items, links, comments }` as JSON, in the out buffer.
#[no_mangle]
pub extern "C" fn song_snapshot(h: u32) -> u32 {
    match with_song(h, |s| s.snapshot()) {
        Some(t) => {
            answer(&t);
            1
        }
        None => 0,
    }
}

// ---- The device registry (M29: the device commands, docs/song.md "Devices") ----
//
// The page hands in its registry's data once (`song_devices`, core/song-devices.js
// deviceSchema) and answers its questions while a command runs: Rust calls the module's one
// import, `env.song_device_ask(ptr, len)` (the question as JSON), and the page writes the
// answer through `song_device_answer(len)` (room for it, which Rust then reads), returning 1
// (0: no answer).

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
extern "C" {
    fn song_device_ask(ptr: *const u8, len: usize) -> u32;
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn song_device_ask(_ptr: *const u8, _len: usize) -> u32 {
    0
}

thread_local! {
    static ANSWER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Room for the answer to the question being asked (`len` bytes), which the page then fills.
#[no_mangle]
pub extern "C" fn song_device_answer(len: usize) -> *mut u8 {
    ANSWER.with(|a| {
        let mut a = a.borrow_mut();
        a.clear();
        a.resize(len, 0);
        a.as_mut_ptr()
    })
}

struct PageRegistry(ripple_song::devices::Schema);

impl ripple_song::devices::Registry for PageRegistry {
    fn schema(&self) -> &ripple_song::devices::Schema {
        &self.0
    }
    fn ask(&self, req: &Value) -> Result<Value, ripple_song::Error> {
        let q = req.to_json();
        // SAFETY: the page reads the question while the call lasts and writes the answer into
        // song_device_answer's buffer.
        let ok = unsafe { song_device_ask(q.as_ptr(), q.len()) };
        if ok == 0 {
            return Err(ripple_song::Error(
                "the device registry gave no answer".into(),
            ));
        }
        let text = ANSWER.with(|a| String::from_utf8(a.borrow().clone()).unwrap_or_default());
        json::parse(&text).map_err(|e| {
            ripple_song::Error(format!("the device registry's answer isn't JSON: {e}"))
        })
    }
}

/// Hands in the device registry's data (deviceSchema's JSON at ptr). 1, or 0 with why.
///
/// # Safety
/// See `take_text`.
#[no_mangle]
pub unsafe extern "C" fn song_devices(ptr: *mut u8, len: usize) -> u32 {
    let text = take_text(ptr, len);
    let schema = json::parse(&text)
        .map_err(|e| ripple_song::Error(e.to_string()))
        .and_then(|v| ripple_song::devices::Schema::from_value(&v));
    match schema {
        Ok(s) => {
            ripple_song::devices::set_registry(std::rc::Rc::new(PageRegistry(s)));
            1
        }
        Err(e) => {
            answer(&e.to_string());
            0
        }
    }
}
