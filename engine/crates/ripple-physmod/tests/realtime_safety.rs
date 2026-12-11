//! Processing never touches the allocator: counted over a long run with gestures changing every
//! block.

use ripple_physmod::bowed::Gesture;
use ripple_physmod::{Violin, BLOCK};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

struct Counting;

static COUNTING: AtomicBool = AtomicBool::new(false);
static CALLS: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if COUNTING.load(Ordering::Relaxed) {
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        System.dealloc(p, l)
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn process_never_allocates() {
    let mut v = Violin::default();
    let mut out = [0.0f32; BLOCK];
    COUNTING.store(true, Ordering::Relaxed);
    for i in 0..2000 {
        let g = Gesture {
            pitch_hz: 200.0 + (i % 50) as f32 * 20.0,
            bow_speed: if i % 300 < 150 { 0.2 } else { -0.2 },
            bow_force: 0.1 + (i % 7) as f32,
            bow_position: 0.05 + (i % 10) as f32 * 0.02,
            vibrato_hz: 5.0,
            vibrato_cents: 20.0,
            ..Default::default()
        };
        v.process(&g, &mut out);
    }
    COUNTING.store(false, Ordering::Relaxed);
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
}
