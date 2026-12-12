//! Simulated hardware: Link Audio between two peers in this process (`ripple_native::link::audio`),
//! over real UDP sockets on the loopback interface. Peer A's "audio callback" writes its master
//! (a numbered ramp, so every sample says where it came from) into its send tap at the pace of
//! 256-frame blocks; A's Link thread streams it to whoever subscribed. Peer B hears A's
//! announce, subscribes, puts the packets in order and fills its receive tap, which B's "audio
//! callback" reads as the two Link Audio input channels. Checks: B plays A's master sample for
//! sample, in order, not long after it was made (by the ghost stamps); a subscription ends with a
//! Bye; and nothing goes out while no one listens.
//!
//! The announce a peer would multicast goes to the other peer's socket (multicast on a CI
//! runner's network isn't dependable).

use ripple_native::link::audio::{Msg, Receiver, Send, Sender, MAX_PACKET};
use ripple_native::tap::Tap;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BLOCK: usize = 256;

fn socket() -> (UdpSocket, SocketAddr) {
    let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    s.set_nonblocking(true).unwrap();
    let a = s.local_addr().unwrap();
    (s, a)
}

/// Both peers' ghost time (one session, one computer: the same clock).
fn ghost(epoch: Instant) -> i64 {
    epoch.elapsed().as_micros() as i64
}

fn deliver(sock: &UdpSocket, group_to: SocketAddr, sends: &mut Vec<Send>) {
    for o in sends.drain(..) {
        let _ = match o {
            Send::Group(d) => sock.send_to(&d, group_to),
            Send::To(to, d) => sock.send_to(&d, to),
        };
    }
}

#[test]
fn a_peer_plays_the_others_master_sample_for_sample() {
    let epoch = Instant::now();
    let (sa, addr_a) = socket();
    let (sb, addr_b) = socket();
    let send_tap = Arc::new(Tap::new(1 << 16));
    let recv_tap = Arc::new(Tap::new(1 << 16));
    let stop = Arc::new(AtomicBool::new(false));
    let made = Arc::new(AtomicU64::new(0));
    let listeners = Arc::new(Mutex::new(0usize));

    // A's audio callback: a ramp, one block every 5.33 ms, while A's Link thread wants it.
    let cb_a = {
        let (tap, stop, made) = (send_tap.clone(), stop.clone(), made.clone());
        std::thread::spawn(move || {
            let mut n = 0u64;
            let start = Instant::now();
            let mut blocks = 0u64;
            while !stop.load(Ordering::Relaxed) {
                if tap.on.load(Ordering::Relaxed) {
                    let base = n;
                    tap.write((0..BLOCK * 2).map(|i| {
                        let frame = base + i as u64 / 2;
                        // Left counts frames; right is its negative.
                        let v = (frame % 1_000_000) as f32 + 1.0;
                        if i % 2 == 0 {
                            v
                        } else {
                            -v
                        }
                    }));
                    n += BLOCK as u64;
                    made.store(n, Ordering::Relaxed);
                }
                blocks += 1;
                let due = start + Duration::from_micros(blocks * 5_333);
                if let Some(d) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(d);
                }
            }
        })
    };

    // A's Link thread: announces, takes subscriptions, streams the tap.
    let link_a = {
        let (tap, stop, listeners) = (send_tap.clone(), stop.clone(), listeners.clone());
        std::thread::spawn(move || {
            let mut s = Sender::new([0xa; 8], "Peer A");
            s.on = true;
            let mut sends = Vec::new();
            let mut buf = [0u8; MAX_PACKET];
            let mut chunk = vec![0.0f32; 8192];
            let mut was = false;
            while !stop.load(Ordering::Relaxed) {
                let now = ghost(epoch);
                while let Ok((n, from)) = sa.recv_from(&mut buf) {
                    if let Some(m) = Msg::decode(&buf[..n]) {
                        s.heard(from, &m, now);
                    }
                }
                s.tick([0x5; 8], now, &mut sends);
                let wanted = s.wanted();
                if wanted && !was {
                    tap.clear();
                }
                was = wanted;
                tap.on.store(wanted, Ordering::Relaxed);
                loop {
                    let n = tap.read(&mut chunk);
                    if n == 0 {
                        break;
                    }
                    s.push(&chunk[..n], ghost(epoch), tap.len() / 2, &mut sends);
                }
                *listeners.lock().unwrap() = s.subscribers();
                deliver(&sa, addr_b, &mut sends);
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };

    // B's Link thread: hears A, subscribes, fills the receive tap in order.
    let choice: Arc<Mutex<Option<[u8; 8]>>> = Arc::new(Mutex::new(None));
    let heard_a = Arc::new(AtomicBool::new(false));
    let late = Arc::new(AtomicU64::new(0));
    let link_b = {
        let (tap, stop, choice, heard_a, late) = (
            recv_tap.clone(),
            stop.clone(),
            choice.clone(),
            heard_a.clone(),
            late.clone(),
        );
        std::thread::spawn(move || {
            let mut r = Receiver::new([0xb; 8]);
            let mut sends = Vec::new();
            let mut play = Vec::new();
            let mut buf = [0u8; MAX_PACKET];
            while !stop.load(Ordering::Relaxed) {
                let now = ghost(epoch);
                while let Ok((n, from)) = sb.recv_from(&mut buf) {
                    if let Some(m) = Msg::decode(&buf[..n]) {
                        r.heard(from, m, now, now, &mut play);
                    }
                }
                heard_a.store(
                    r.channels().any(|c| c.name == "Peer A" && c.at == addr_a),
                    Ordering::Relaxed,
                );
                let want = *choice.lock().unwrap();
                r.choose(want, &mut sends);
                r.tick(now, &mut sends);
                tap.on.store(r.from.is_some(), Ordering::Relaxed);
                tap.write(play.drain(..));
                late.store(r.late.max(0) as u64, Ordering::Relaxed);
                deliver(&sb, addr_a, &mut sends);
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };

    let wait = |what: &str, secs: f64, ok: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !ok() {
            assert!(t.elapsed().as_secs_f64() < secs, "{what} within {secs} s");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait("B hears A's announce", 3.0, &|| {
        heard_a.load(Ordering::Relaxed)
    });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        made.load(Ordering::Relaxed),
        0,
        "nothing is made while no one listens"
    );
    *choice.lock().unwrap() = Some([0xa; 8]);
    wait("A has a listener", 3.0, &|| *listeners.lock().unwrap() == 1);

    // B's audio callback: reads its two Link Audio channels for a second.
    let mut got = Vec::new();
    let mut buf = vec![0.0f32; BLOCK * 2];
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(1200) {
        let n = recv_tap.read(&mut buf);
        got.extend_from_slice(&buf[..n]);
        std::thread::sleep(Duration::from_millis(5));
    }
    *choice.lock().unwrap() = None;
    wait("the Bye ends the subscription", 3.0, &|| {
        *listeners.lock().unwrap() == 0
    });
    let late_ms = late.load(Ordering::Relaxed) as f64 / 1000.0;
    stop.store(true, Ordering::Relaxed);
    for t in [cb_a, link_a, link_b] {
        t.join().unwrap();
    }

    eprintln!(
        "Link Audio: {} frames of the peer's master played in order, {late_ms:.1} ms behind",
        got.len() / 2
    );
    // A second of A's master, in order, sample for sample.
    assert!(got.len() >= 2 * 40_000, "{} frames", got.len() / 2);
    let first = got[0];
    assert!(first >= 1.0, "{first}");
    for (i, f) in got.chunks(2).enumerate() {
        let want = first + i as f32;
        assert_eq!(f[0], want, "frame {i}");
        assert_eq!(f[1], -want, "frame {i}");
    }
    // The ghost stamps say how long after it was made it arrived: a few blocks on loopback.
    assert!(late_ms > 0.0 && late_ms < 50.0, "{late_ms} ms");
}

/// The audio callback's side, on the virtual interface: Link Audio's channels come in past the
/// interface's two (a track monitoring them plays the peer), the master goes to the send tap,
/// and the Tempo Follower's tap gets the chosen input, sample for sample.
#[test]
fn the_callback_plays_link_audio_as_inputs_and_taps_the_master_and_the_follower() {
    use ripple_native::audio::{link_audio_channel, Shared};
    use ripple_native::sim::{self, Loopback, Options};
    use ripple_native::{config, Backend, Msg as Page};
    let _one = sim::exclusive();
    let (mut b, engine) = Backend::new(config(512));
    let lc = link_audio_channel(2);
    assert_eq!(lc, 2);
    assert_eq!(link_audio_channel(0), 2, "never inputs 1 and 2");
    assert_eq!(link_audio_channel(8), 8);
    for m in [
        serde_json::json!({ "type": "input", "track": 0, "channel": lc, "stereo": true }),
        serde_json::json!({ "type": "monitor", "track": 0, "mode": "in" }),
    ] {
        b.handle(serde_json::from_value::<Page>(m).unwrap());
    }
    let shared = Arc::new(Shared::default());
    // The peer's channel: a click at frame 1000.
    let mut peer = vec![0.0f32; 2 * 4000];
    peer[2 * 1000] = 0.9;
    peer[2 * 1000 + 1] = 0.9;
    shared.link_recv.write(peer.into_iter());
    shared.link_recv.on.store(true, Ordering::Relaxed);
    shared.link_send.on.store(true, Ordering::Relaxed);
    shared.follow_channel.set(Some(1));
    shared.follow.on.store(true, Ordering::Relaxed);
    // Input 2: a ramp, for the follower's tap.
    let ramp: Vec<f32> = (0..8000).map(|i| i as f32 / 8000.0).collect();
    let o = Options {
        block: 128,
        real_time: false,
        capture: 8000,
        ..Options::at(128)
    };
    let dev = Loopback::start_with(
        engine,
        o,
        vec![vec![0.0; 8000], ramp.clone()],
        shared.clone(),
    );
    dev.run_until(6000, || b.collect());
    let (_e, cap, _) = dev.stop();
    // The peer's click, heard through the monitoring track.
    let heard = sim::onset(&cap.output[0], 0, 0.2).expect("the peer's click is heard");
    assert!(heard >= 1000, "{heard}");
    // The master went to the send tap as it went out.
    let mut sent = vec![0.0f32; shared.link_send.len()];
    shared.link_send.read(&mut sent);
    let sent_l: Vec<f32> = sent.chunks(2).map(|f| f[0]).collect();
    assert!(sent_l.len() >= 4000, "{}", sent_l.len());
    let at = sim::onset(&sent_l, 0, 0.2).expect("the master is sent");
    assert_eq!(sent_l[at], cap.output[0][heard], "the same sample");
    let energy = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
    assert!(
        (energy(&sent_l) - energy(&cap.output[0])).abs() < 1e-4,
        "and nothing else"
    );
    // The follower heard input 2 in order (from wherever the ramp had reached).
    let mut f = vec![0.0f32; shared.follow.len()];
    shared.follow.read(&mut f);
    assert!(f.len() >= 4000);
    let step = 1.0 / 8000.0;
    let ramp_part = f
        .iter()
        .skip_while(|&&x| x == 0.0)
        .copied()
        .collect::<Vec<_>>();
    for w in ramp_part.windows(2).take(3000) {
        assert!((w[1] - w[0] - step).abs() < 1e-6, "{w:?}");
    }
}

/// Counts allocations and frees on threads that ask for it (the test's own "audio thread").
struct Counting;
static COUNTED: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static COUNTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        if COUNTING.with(|c| c.get()) {
            COUNTED.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { std::alloc::System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        if COUNTING.with(|c| c.get()) {
            COUNTED.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { std::alloc::System.dealloc(p, l) }
    }
}
#[global_allocator]
static ALLOC: Counting = Counting;

/// The output callback with Link Audio coming in and going out and the Tempo Follower
/// listening never allocates or frees (the audio thread's rule).
#[test]
fn the_callbacks_taps_never_allocate() {
    use ripple_native::audio::{input_ring, OutputCallback, Shared};
    use ripple_native::{config, Backend};
    let (_b, engine) = Backend::new(config(512));
    let shared = Arc::new(Shared::default());
    let (back, _gone) = std::sync::mpsc::channel();
    let (mut tx, rx) = input_ring(128, 2);
    let mut cb = OutputCallback::with_engine(engine, &back, 2, 2, rx, shared.clone());
    shared.link_recv.on.store(true, Ordering::Relaxed);
    shared.link_send.on.store(true, Ordering::Relaxed);
    shared.follow.on.store(true, Ordering::Relaxed);
    shared.follow_channel.set(Some(0));
    let mut out = vec![0.0f32; 256];
    let mut sink = vec![0.0f32; 4096];
    for i in 0..200 {
        for k in 0..256 {
            let _ = tx.push((k as f32 * 0.01).sin());
        }
        shared.link_recv.write((0..256).map(|k| k as f32 * 0.001));
        if i >= 20 {
            COUNTING.with(|c| c.set(true));
        }
        cb.run(&mut out, 1_000_000);
        COUNTING.with(|c| c.set(false));
        shared.link_send.read(&mut sink);
        shared.follow.read(&mut sink);
    }
    assert_eq!(
        COUNTED.load(Ordering::Relaxed),
        0,
        "allocations on the audio thread"
    );
}
