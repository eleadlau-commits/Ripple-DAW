//! Simulated hardware: two Ableton Link peers in this process (the clean-room implementation in
//! `ripple_native::link`) talking over real UDP sockets on the loopback interface, each on its
//! own thread and its own clock (seconds apart), each with a pretend transport that follows the
//! session's tempo and takes its phase lock's nudges as the engine does. Checks what the manual
//! check with Live listened for: the newcomer joins and takes the session's tempo, a tempo
//! change crosses over, and the two downbeats line up (the phase at a quantum of 4).
//!
//! The datagrams a peer would multicast go to the other peer's discovery socket (multicast on
//! a CI runner's network isn't dependable; `link::tests::two_links_on_this_computer` covers it
//! where it is).

use ripple_native::link::{phase_offset, random_id, Core, Event, Out, PhaseLock};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// What a peer shows the test: its app's beat at a real moment, and its tempo, peers, session.
#[derive(Debug, Clone, Copy, Default)]
struct View {
    at: Option<Instant>,
    beat: f64,
    bpm: f64,
    /// The session's tempo as its Core holds it.
    session_bpm: f64,
    peers: usize,
    nudges: u32,
    session: [u8; 8],
}

impl View {
    /// The app's beat at real moment `t`.
    fn beat_at(&self, t: Instant) -> f64 {
        let at = self.at.expect("running");
        let dt = if t >= at {
            (t - at).as_secs_f64()
        } else {
            -(at - t).as_secs_f64()
        };
        self.beat + dt * self.bpm / 60.0
    }
}

enum Ask {
    Play,
    Tempo(f64),
    FollowOnly,
}

struct Peer {
    view: Arc<Mutex<View>>,
    ask: mpsc::Sender<Ask>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    discovery: SocketAddr,
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A peer at `bpm` whose clock reads `skew_us` off the real one. Its Alives go to `others`
/// (set once both exist).
fn peer(bpm: f64, skew_us: i64, others: Arc<Mutex<Vec<SocketAddr>>>) -> Peer {
    let disc = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let meas = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    disc.set_nonblocking(true).unwrap();
    meas.set_nonblocking(true).unwrap();
    let discovery = disc.local_addr().unwrap();
    let endpoint = match meas.local_addr().unwrap() {
        SocketAddr::V4(a) => SocketAddrV4::new(*a.ip(), a.port()),
        _ => unreachable!(),
    };
    let view = Arc::new(Mutex::new(View::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let (ask, asks) = mpsc::channel();
    let (v, s) = (view.clone(), stop.clone());
    let thread = std::thread::spawn(move || {
        let origin = Instant::now();
        let now = || origin.elapsed().as_micros() as i64 + skew_us + 10_000_000;
        let mut core = Core::new(random_id(), bpm, now(), Some(endpoint));
        let mut lock = PhaseLock::default();
        let mut app_bpm = bpm;
        let mut playing = false;
        let mut beat = 0.0f64;
        let mut last = Instant::now();
        let mut nudges = 0;
        let mut out = Vec::new();
        let mut buf = [0u8; 512];
        let mut next_look = 0;
        while !s.load(Ordering::Relaxed) {
            // The app's transport, at its tempo.
            let t = Instant::now();
            if playing {
                beat += (t - last).as_secs_f64() * app_bpm / 60.0;
            }
            last = t;
            while let Ok(a) = asks.try_recv() {
                match a {
                    Ask::Play => {
                        playing = true;
                        core.set_playing(true, now());
                    }
                    Ask::Tempo(b) => {
                        // Follow Only greys out the app's tempo.
                        if !core.follow_only {
                            app_bpm = b;
                        }
                        core.set_tempo(b, now());
                    }
                    Ask::FollowOnly => core.set_follow_only(true, playing, now()),
                }
            }
            while let Ok((n, from)) = meas.recv_from(&mut buf) {
                core.measurement(from, &buf[..n], now(), &mut out);
            }
            while let Ok((n, from)) = disc.recv_from(&mut buf) {
                core.discovery(from, &buf[..n], now(), &mut out);
            }
            for e in core.events.drain(..) {
                if let Event::Tempo(b) = e {
                    app_bpm = b; // the page follows the session's tempo
                }
            }
            let n = now();
            if n >= next_look {
                next_look = n + 5_000;
                let app = playing.then_some((beat, app_bpm));
                let frames = lock.step(&mut core, n, app);
                if frames != 0 {
                    nudges += 1;
                    beat += frames as f64 * app_bpm / 60.0 / 48_000.0;
                }
            }
            core.tick(now(), &mut out);
            let to = others.lock().unwrap().clone();
            for o in out.drain(..) {
                let _ = match o {
                    Out::Multicast(d) => {
                        for a in &to {
                            let _ = disc.send_to(&d, a);
                        }
                        Ok(0)
                    }
                    Out::Discovery(a, d) => disc.send_to(&d, a),
                    Out::Measure(a, d) => meas.send_to(&d, a),
                };
            }
            *v.lock().unwrap() = View {
                at: Some(t),
                beat,
                bpm: app_bpm,
                session_bpm: core.bpm(),
                peers: core.peers(),
                nudges,
                session: core.session,
            };
            std::thread::sleep(Duration::from_micros(500));
        }
        let to = others.lock().unwrap().clone();
        for a in &to {
            let _ = disc.send_to(&core.bye(), a);
        }
    });
    Peer {
        view,
        ask,
        stop,
        thread: Some(thread),
        discovery,
    }
}

fn wait_for(what: &str, secs: f64, mut ok: impl FnMut() -> bool) -> f64 {
    let t = Instant::now();
    while t.elapsed().as_secs_f64() < secs {
        if ok() {
            return t.elapsed().as_secs_f64();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{what}: not within {secs} s");
}

/// The two apps' phase apart at a quantum of 4 at one real moment, ms (at a's tempo).
fn apart_ms(a: &Peer, b: &Peer) -> f64 {
    let (va, vb) = (*a.view.lock().unwrap(), *b.view.lock().unwrap());
    let t = Instant::now();
    phase_offset(va.beat_at(t), vb.beat_at(t), 4.0) * 60_000.0 / va.bpm
}

#[test]
fn two_link_peers_on_loopback_agree_on_tempo_and_phase() {
    let to_a = Arc::new(Mutex::new(Vec::new()));
    let to_b = Arc::new(Mutex::new(Vec::new()));
    // a plays alone at 120 (its session takes its phase); b comes a second later at 95 bpm, its
    // clock 7 s behind. (Sessions founded within half a second of each other are a tie, which
    // the lesser random id breaks: a second makes a's the older for sure.)
    let a = peer(120.0, 0, to_a.clone());
    a.ask.send(Ask::Play).unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    let b = peer(95.0, -7_000_000, to_b.clone());
    to_a.lock().unwrap().push(b.discovery);
    to_b.lock().unwrap().push(a.discovery);

    let joined = wait_for("b joins a's session", 5.0, || {
        let (va, vb) = (*a.view.lock().unwrap(), *b.view.lock().unwrap());
        va.peers == 1 && vb.peers == 1 && va.session == vb.session
    });
    let vb = *b.view.lock().unwrap();
    println!(
        "Link: joined in {:.0} ms, b's tempo {} (its session's {})",
        joined * 1e3,
        vb.bpm,
        vb.session_bpm
    );
    assert!(
        (vb.bpm - 120.0).abs() < 0.01,
        "the newcomer takes the session's tempo"
    );

    // b starts its transport out of phase: its lock moves it into a's bar at once.
    b.ask.send(Ask::Play).unwrap();
    // The best of several looks over a second (a look can land on a thread that just slept).
    let mut settled = f64::MAX;
    std::thread::sleep(Duration::from_millis(400));
    for _ in 0..20 {
        settled = settled.min(apart_ms(&a, &b).abs());
        std::thread::sleep(Duration::from_millis(50));
    }
    let nudges = b.view.lock().unwrap().nudges;
    println!("Link: b in phase with a: {settled:.3} ms apart at quantum 4, {nudges} nudges");
    assert!(settled < 2.0, "{settled:.3} ms apart");

    // a changes the tempo: b follows, and they stay in phase.
    a.ask.send(Ask::Tempo(128.0)).unwrap();
    let followed = wait_for("b follows a's tempo", 3.0, || {
        (b.view.lock().unwrap().bpm - 128.0).abs() < 0.01
    });
    std::thread::sleep(Duration::from_millis(500));
    let mut after = f64::MAX;
    for _ in 0..20 {
        after = after.min(apart_ms(&a, &b).abs());
        std::thread::sleep(Duration::from_millis(50));
    }
    println!(
        "Link: tempo 128 crossed over in {:.0} ms; {after:.3} ms apart after it",
        followed * 1e3
    );
    assert!(after < 2.0, "{after:.3} ms apart after the tempo change");
}

#[test]
fn two_link_peers_started_together_settle_on_one_session_and_tempo() {
    // Founded within the protocol's half-second tie: the lesser id wins, either way one
    // session and one tempo.
    let to_a = Arc::new(Mutex::new(Vec::new()));
    let to_b = Arc::new(Mutex::new(Vec::new()));
    let a = peer(100.0, 3_000_000, to_a.clone());
    let b = peer(140.0, -2_000_000, to_b.clone());
    to_a.lock().unwrap().push(b.discovery);
    to_b.lock().unwrap().push(a.discovery);
    let took = wait_for("one session and tempo", 5.0, || {
        let (va, vb) = (*a.view.lock().unwrap(), *b.view.lock().unwrap());
        va.peers == 1 && vb.peers == 1 && va.session == vb.session && (va.bpm - vb.bpm).abs() < 0.01
    });
    let va = *a.view.lock().unwrap();
    println!(
        "Link: started together, one session at {} bpm in {:.0} ms",
        va.bpm,
        took * 1e3
    );
    assert!((va.bpm - 100.0).abs() < 0.01 || (va.bpm - 140.0).abs() < 0.01);
}

#[test]
fn a_follow_only_peer_takes_the_sessions_tempo_and_never_sends_its_own() {
    let to_a = Arc::new(Mutex::new(Vec::new()));
    let to_b = Arc::new(Mutex::new(Vec::new()));
    let a = peer(120.0, 0, to_a.clone());
    a.ask.send(Ask::Play).unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    let b = peer(95.0, -7_000_000, to_b.clone());
    b.ask.send(Ask::FollowOnly).unwrap();
    to_a.lock().unwrap().push(b.discovery);
    to_b.lock().unwrap().push(a.discovery);
    wait_for("b joins a's session", 5.0, || {
        let (va, vb) = (*a.view.lock().unwrap(), *b.view.lock().unwrap());
        va.session == vb.session && (vb.bpm - 120.0).abs() < 0.01
    });
    // b's own tempo stays home; a's reaches b.
    b.ask.send(Ask::Tempo(150.0)).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let va = *a.view.lock().unwrap();
    assert!(
        (va.session_bpm - 120.0).abs() < 0.01,
        "a's session: {}",
        va.session_bpm
    );
    assert!((va.bpm - 120.0).abs() < 0.01);
    a.ask.send(Ask::Tempo(111.0)).unwrap();
    let took = wait_for("b follows a's tempo", 3.0, || {
        (b.view.lock().unwrap().bpm - 111.0).abs() < 0.01
    });
    println!(
        "Link Follow Only: a's tempo reached b in {:.0} ms; b's never left",
        took * 1e3
    );
}
