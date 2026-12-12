//! A patch's console: what it printed while it played (`[print]`, Pd's errors), and how many of
//! its ticks made Pd allocate memory on the audio thread.
//!
//! The audio side writes, the control side reads, and neither waits: the text goes through a
//! ring of [`SIZE`] bytes (what doesn't fit while nobody reads is dropped and counted), and the
//! count is an atomic. Every loaded patch's console is kept here (weakly) for [`reports`], which
//! the page asks for while a patch's card shows its console.

use std::sync::atomic::{AtomicU32, AtomicU8, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock, Weak};

/// Bytes a console holds between reads.
pub const SIZE: usize = 8192;
/// Bytes read from Pd's log after each call into a patch.
pub const CHUNK: usize = 256;

pub struct Console {
    hash: u64,
    errors: String,
    ring: Box<[AtomicU8]>,
    /// Bytes written (audio side) and read (control side) so far.
    head: AtomicUsize,
    tail: AtomicUsize,
    dropped: AtomicUsize,
    allocating: AtomicU32,
}

impl Console {
    /// A console for the patch numbered `hash`, which printed `errors` while it loaded.
    pub fn new(hash: u64, errors: String) -> Arc<Console> {
        Arc::new(Console {
            hash,
            errors,
            ring: (0..SIZE).map(|_| AtomicU8::new(0)).collect(),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            dropped: AtomicUsize::new(0),
            allocating: AtomicU32::new(0),
        })
    }

    /// Adds printed text (audio side: no allocation, no waiting).
    pub fn print(&self, bytes: &[u8]) {
        let h = self.head.load(Relaxed);
        let t = self.tail.load(Acquire);
        let room = SIZE - (h - t);
        let n = bytes.len().min(room);
        for (i, b) in bytes[..n].iter().enumerate() {
            self.ring[(h + i) % SIZE].store(*b, Relaxed);
        }
        if n < bytes.len() {
            self.dropped.fetch_add(bytes.len() - n, Relaxed);
        }
        self.head.store(h + n, Release);
    }

    /// Counts a tick in which the patch made Pd allocate (audio side).
    pub fn allocated(&self) {
        self.allocating.fetch_add(1, Relaxed);
    }

    /// The text printed since the last call (control side).
    pub fn take(&self) -> String {
        let h = self.head.load(Acquire);
        let t = self.tail.load(Relaxed);
        let bytes: Vec<u8> = (t..h).map(|i| self.ring[i % SIZE].load(Relaxed)).collect();
        self.tail.store(h, Release);
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// The text printed since the last call, into `buf` (as much as fits; the rest stays for
    /// the next call): how many bytes. No allocation (an isolated patch's process sends it on).
    pub fn take_into(&self, buf: &mut [u8]) -> usize {
        let h = self.head.load(Acquire);
        let t = self.tail.load(Relaxed);
        let n = (h - t).min(buf.len());
        for (i, b) in buf[..n].iter_mut().enumerate() {
            *b = self.ring[(t + i) % SIZE].load(Relaxed);
        }
        self.tail.store(t + n, Release);
        n
    }

    /// Ticks that made Pd allocate so far.
    pub fn allocating(&self) -> u32 {
        self.allocating.load(Relaxed)
    }

    /// Bytes dropped because nobody read them in time.
    pub fn dropped(&self) -> usize {
        self.dropped.load(Relaxed)
    }

    pub fn hash(&self) -> u64 {
        self.hash
    }

    /// What Pd printed while the patch loaded.
    pub fn errors(&self) -> &str {
        &self.errors
    }
}

fn all() -> &'static Mutex<Vec<Weak<Console>>> {
    static S: OnceLock<Mutex<Vec<Weak<Console>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Keeps a new patch's console for [`reports`] (control side).
pub(crate) fn keep(c: &Arc<Console>) {
    let mut v = all().lock().unwrap_or_else(|e| e.into_inner());
    v.retain(|w| w.strong_count() > 0);
    v.push(Arc::downgrade(c));
}

/// One patch's console, as read now: every loaded copy of the patch together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub hash: u64,
    /// What it printed while it loaded.
    pub errors: String,
    /// What it printed since the last report.
    pub text: String,
    /// Ticks so far in which it made Pd allocate on the audio thread.
    pub allocating: u32,
    /// Bytes of text lost because they weren't read in time.
    pub dropped: usize,
}

/// Every loaded patch's console (control side), by patch, in the order they were loaded.
pub fn reports() -> Vec<Report> {
    let mut v = all().lock().unwrap_or_else(|e| e.into_inner());
    v.retain(|w| w.strong_count() > 0);
    let mut out: Vec<Report> = Vec::new();
    for c in v.iter().filter_map(Weak::upgrade) {
        let i = match out.iter().position(|r| r.hash == c.hash) {
            Some(i) => i,
            None => {
                out.push(Report {
                    hash: c.hash,
                    errors: c.errors.clone(),
                    ..Report::default()
                });
                out.len() - 1
            }
        };
        let r = &mut out[i];
        r.text.push_str(&c.take());
        r.allocating += c.allocating();
        r.dropped += c.dropped();
    }
    out
}

/// [`reports`] as JSON, for the page: `[{ "hash": "<16 hex digits>", "errors", "text",
/// "allocating", "dropped" }]`.
pub fn reports_json() -> String {
    let mut s = String::from("[");
    for (i, r) in reports().iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"hash\":\"{:016x}\",\"errors\":{},\"text\":{},\"allocating\":{},\"dropped\":{}}}",
            r.hash,
            json_string(&r.errors),
            json_string(&r.text),
            r.allocating,
            r.dropped
        ));
    }
    s.push(']');
    s
}

/// A string as a JSON string.
pub fn json_string(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_keeps_text_in_order_and_counts_what_it_drops() {
        let c = Console::new(7, "e".into());
        c.print(b"hello ");
        c.print(b"world");
        assert_eq!(c.take(), "hello world");
        assert_eq!(c.take(), "");
        let big = vec![b'x'; SIZE + 10];
        c.print(&big);
        assert_eq!(c.dropped(), 10);
        assert_eq!(c.take().len(), SIZE);
        c.print(b"again");
        assert_eq!(c.take(), "again");
        c.print(b"in parts");
        let mut buf = [0u8; 3];
        assert_eq!(c.take_into(&mut buf), 3);
        assert_eq!(&buf, b"in ");
        assert_eq!(c.take(), "parts");
        assert_eq!(c.take_into(&mut buf), 0);
    }

    #[test]
    fn json_strings_escape() {
        assert_eq!(json_string("a\"b\\\n\u{1}"), "\"a\\\"b\\\\\\n\\u0001\"");
    }
}
