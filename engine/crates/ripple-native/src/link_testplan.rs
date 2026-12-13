//! Ableton's published Link test plan (<https://ableton.github.io/link/#test-plan>), as far as
//! it can be run without real hardware or Live: each test is named after a case of the plan
//! (TEMPO-n, BEATTIME-n, STARTSTOPSTATE-n, ARRANGEMENT-n), plus the quantum, peers joining
//! and leaving, Tempo Only and Follow Only (Live 13). Only the plan's text was used, never
//! Link's code. What needs real hardware or Live is listed in the project's manual checks.
//!
//! Each test runs several Ripples on a pretend network ([`Net`]): each its own [`Core`], its own
//! clock (seconds apart), and a pretend app ([`App`]) driven as the desktop app's Link thread
//! drives the engine (`link::run`): the phase lock every 5 ms with its nudges applied, the
//! Locator for Arrangement Sync, and Link's news followed as the page follows it (`sync.js`).
//! The cases about the page (TEMPO-3, loading a song) are in `app/web/lite/sync.test.mjs`.

use super::*;

const MS: i64 = 1_000;
const STEP: i64 = 500; // the pretend network's latency and the step, µs
const LOOK: i64 = 5 * MS; // the phase lock looks every 5 ms, as `run` does

/// The same tempo, as Link's µs per beat carries it.
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

/// A Ripple's transport as the engine plays it, and what the page does with Link's news.
struct App {
    playing: bool,
    /// The engine's heard beat (quarter notes from bar one: the arrangement's beat too).
    beat: f64,
    bpm: f64,
    lock: PhaseLock,
    locator: Locator,
    /// Whether the transport's last start was the app's own.
    own: bool,
    /// The phase lock's nudges since the app joined (frames each).
    nudges: Vec<i64>,
    next_look: i64,
}

struct Node {
    core: Core,
    app: App,
    /// This Ripple's clock reads the network's time less this (µs).
    skew: i64,
    addr: SocketAddr,
    /// Off the network (its datagrams lost both ways).
    gone: bool,
}

impl Node {
    fn now(&self, t: i64) -> i64 {
        t - self.skew
    }
}

/// Several Ripples on a pretend network, at network time `t` (µs).
struct Net {
    nodes: Vec<Node>,
    t: i64,
    /// Datagrams on their way: (to node, from address, datagram).
    wire: Vec<(usize, SocketAddr, Out)>,
}

fn addr(i: usize) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::new(10, 0, 0, 1 + i as u8), 20808))
}

fn endpoint(i: usize) -> Option<SocketAddrV4> {
    match addr(i) {
        SocketAddr::V4(a) => Some(a),
        _ => None,
    }
}

impl Net {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            t: 20_000_000,
            wire: Vec::new(),
        }
    }

    /// A Ripple turns Link on now, at `bpm`, its clock `skew` µs behind the network's; returns
    /// its index.
    fn join(&mut self, bpm: f64, skew: i64) -> usize {
        let i = self.nodes.len();
        let mut id = [0u8; 8];
        id[0] = 0x10 + i as u8; // later Ripples have greater ids: no tie goes their way
        let core = Core::new(id, bpm, self.t - skew, endpoint(i));
        self.nodes.push(Node {
            core,
            app: App {
                playing: false,
                beat: 0.0,
                bpm,
                lock: PhaseLock::default(),
                locator: Locator::default(),
                own: true,
                nudges: Vec::new(),
                next_look: 0,
            },
            skew,
            addr: addr(i),
            gone: false,
        });
        i
    }

    fn node(&mut self, i: usize) -> &mut Node {
        &mut self.nodes[i]
    }

    /// Runs the network and every Ripple for `us` µs.
    fn run(&mut self, us: i64) {
        let end = self.t + us;
        while self.t < end {
            self.step();
        }
    }

    fn step(&mut self) {
        let t = self.t;
        let wire = std::mem::take(&mut self.wire);
        let n = self.nodes.len();
        let mut sent: Vec<(usize, Out)> = Vec::new();
        for (to, from, o) in wire {
            let node = &mut self.nodes[to];
            if node.gone {
                continue;
            }
            let now = node.now(t);
            let mut out = Vec::new();
            match o {
                Out::Measure(_, d) => node.core.measurement(from, &d, now, &mut out),
                Out::Multicast(d) | Out::Discovery(_, d) => {
                    node.core.discovery(from, &d, now, &mut out)
                }
            }
            sent.extend(out.into_iter().map(|o| (to, o)));
        }
        for (i, node) in self.nodes.iter_mut().enumerate() {
            if node.gone {
                continue;
            }
            let now = node.now(t);
            // The transport rolls at the app's tempo.
            if node.app.playing {
                node.app.beat += STEP as f64 * node.app.bpm / 60e6;
            }
            // The phase lock and the Locator, every 5 ms, as `run` drives them.
            if now >= node.app.next_look {
                node.app.next_look = now + LOOK;
                let app = node.app.playing.then_some((node.app.beat, node.app.bpm));
                let nudge = node.app.lock.step(&mut node.core, now, app);
                if nudge != 0 {
                    node.app.nudges.push(nudge);
                }
                let nudged =
                    nudge as f64 * node.app.bpm / (60.0 * ripple_engine::SAMPLE_RATE as f64);
                node.app.beat += nudged;
                if node.core.arrange {
                    let settle = PHASE_SETTLE
                        + ripple_engine::nudge_frames(nudge) as i64 * 1_000_000
                            / ripple_engine::SAMPLE_RATE as i64;
                    let session = node.core.beats_at(now);
                    let a = node.app.playing.then_some(node.app.beat);
                    if let Some(song) =
                        node.app
                            .locator
                            .step(now, a, session, nudged, settle, node.app.own)
                    {
                        node.core.set_arrangement(song, now);
                    }
                }
            }
            // Link's news, followed as the page does (sync.js `link`).
            for e in std::mem::take(&mut node.core.events) {
                match e {
                    Event::Tempo(b) => node.app.bpm = b,
                    Event::Locate(b) => {
                        node.app.beat = b;
                        node.app.locator.asked(now);
                    }
                    Event::Playing(p) => {
                        if p != node.app.playing {
                            node.app.playing = p;
                            node.app.own = false;
                        }
                    }
                }
            }
            let mut out = Vec::new();
            node.core.tick(now, &mut out);
            sent.extend(out.into_iter().map(|o| (i, o)));
        }
        for (from, o) in sent {
            let src = self.nodes[from].addr;
            match o {
                Out::Multicast(d) => {
                    for to in (0..n).filter(|&j| j != from) {
                        self.wire.push((to, src, Out::Multicast(d.clone())));
                    }
                }
                Out::Discovery(to, d) => {
                    if let Some(j) = self.nodes.iter().position(|x| x.addr == to) {
                        self.wire.push((j, src, Out::Discovery(to, d)));
                    }
                }
                Out::Measure(to, d) => {
                    if let Some(j) = self.nodes.iter().position(|x| x.addr == to) {
                        self.wire.push((j, src, Out::Measure(to, d)));
                    }
                }
            }
        }
        self.t += STEP;
    }

    /// The user presses Play or Stop in Ripple `i` (Follow Only greys them out: not here).
    fn press_play(&mut self, i: usize, playing: bool) {
        let t = self.t;
        let node = self.node(i);
        let now = node.now(t);
        node.app.playing = playing;
        node.app.own = true;
        // As `run`: the engine's change goes to the session unless it was asked for.
        if playing != node.core.start_stop.playing {
            node.core.set_playing(playing, now);
        }
    }

    /// The user jumps the playhead in Ripple `i` to `beat`.
    fn jump(&mut self, i: usize, beat: f64) {
        self.node(i).app.beat = beat;
    }

    /// The user sets the tempo in Ripple `i` (the page sends the song's tempo to Link).
    fn set_tempo(&mut self, i: usize, bpm: f64) {
        let t = self.t;
        let node = self.node(i);
        let now = node.now(t);
        if !node.core.follow_only {
            node.app.bpm = bpm;
        }
        node.core.set_tempo(bpm, now);
    }

    /// Ripple `i`'s phase against the session's at quantum `q`, in ms (0: in phase).
    fn off_ms(&self, i: usize, q: f64) -> f64 {
        let n = &self.nodes[i];
        // The app's beat is as of the last step's time.
        let now = n.now(self.t - STEP);
        phase_offset(n.core.beats_at(now), n.app.beat, q) * 60_000.0 / n.app.bpm
    }

    /// Ripples `i` and `j`'s transports apart at quantum `q`, in ms.
    fn apart_ms(&self, i: usize, j: usize, q: f64) -> f64 {
        let (a, b) = (&self.nodes[i].app, &self.nodes[j].app);
        phase_offset(a.beat, b.beat, q) * 60_000.0 / a.bpm
    }

    fn session(&self, i: usize) -> Id {
        self.nodes[i].core.session
    }
}

/// Two Ripples a second apart in one session: a plays, b at `b_bpm` joins.
fn two(a_bpm: f64, b_bpm: f64) -> Net {
    let mut net = Net::new();
    net.join(a_bpm, 0);
    net.run(1_000_000);
    net.join(b_bpm, 7_000_000);
    net.run(1_500_000);
    assert_eq!(net.session(0), net.session(1), "b joined a's session");
    assert_eq!(net.nodes[0].core.peers(), 1);
    net
}

#[test]
fn tempo_1_tempo_changes_cross_both_ways_before_and_after_playback_starts() {
    let mut net = two(120.0, 120.0);
    // Stopped: a's change reaches b, then b's reaches a.
    net.set_tempo(0, 131.0);
    net.run(200 * MS);
    assert!(same(net.nodes[1].app.bpm, 131.0));
    net.set_tempo(1, 87.0);
    net.run(200 * MS);
    assert!(same(net.nodes[0].app.bpm, 87.0));
    // Playing: the same, and the two stay in phase through it.
    net.press_play(0, true);
    net.run(500 * MS);
    assert!(net.nodes[1].app.playing);
    for (who, bpm) in [(0, 140.0), (1, 96.5), (0, 120.0)] {
        net.set_tempo(who, bpm);
        net.run(300 * MS);
        for (i, n) in net.nodes.iter().enumerate() {
            assert!(same(n.app.bpm, bpm), "Ripple {i} at {bpm}");
        }
        let d = net.apart_ms(0, 1, 4.0);
        assert!(d.abs() < 1.0, "{d} ms apart after {bpm} bpm");
    }
}

#[test]
fn tempo_2_joining_takes_the_sessions_tempo_and_leaves_it_as_it_is() {
    let mut net = two(130.0, 99.0);
    assert!(
        same(net.nodes[0].core.bpm(), 130.0),
        "the session keeps 130"
    );
    assert!(same(net.nodes[1].app.bpm, 130.0), "the newcomer adopts it");
    assert_eq!(net.nodes[0].app.bpm, 130.0);
    net.run(1_000_000);
    assert!(same(net.nodes[0].core.bpm(), 130.0));
}

#[test]
fn tempo_4_the_extremes_20_and_999_bpm_stay_in_sync() {
    for bpm in [20.0, 999.0] {
        let mut net = two(bpm, 120.0);
        assert!(same(net.nodes[1].app.bpm, bpm));
        net.press_play(0, true);
        net.run(1_000_000);
        assert!(net.nodes[1].app.playing);
        // At 999 bpm a beat is 60 ms: the two are still within a millisecond of each other.
        for q in [1.0, 4.0] {
            let d = net.apart_ms(0, 1, q);
            assert!(d.abs() < 1.0, "{bpm} bpm, quantum {q}: {d} ms apart");
        }
    }
    // Out of range is clamped to Link's range, as the plan's narrower apps would.
    assert_eq!(bpm_of(micros_per_beat(1500.0)), 999.0);
    assert_eq!(bpm_of(micros_per_beat(5.0)), 20.0);
}

#[test]
fn tempo_5_link_on_or_off_alone_leaves_the_tempo_as_it_is() {
    let mut net = Net::new();
    net.join(97.3, 0);
    net.run(500 * MS);
    assert!(net.nodes[0].core.events.is_empty());
    assert!((net.nodes[0].core.bpm() - 97.3).abs() < 1e-3);
    assert_eq!(net.nodes[0].app.bpm, 97.3, "the app's own tempo, untouched");
}

#[test]
fn beattime_1_link_on_alone_moves_no_beat() {
    let mut net = Net::new();
    // The app plays from bar 3 and a bit, then turns Link on: its beat is never nudged, the
    // session takes its phase.
    net.join(120.0, 0);
    net.node(0).app.beat = 8.37;
    net.press_play(0, true);
    net.run(2_000_000);
    net.set_tempo(0, 133.0);
    net.run(2_000_000);
    assert!(
        net.nodes[0].app.nudges.is_empty(),
        "{:?}",
        net.nodes[0].app.nudges
    );
    assert!(
        net.off_ms(0, 4.0).abs() < 0.1,
        "the session follows the app: {}",
        net.off_ms(0, 4.0)
    );
}

#[test]
fn beattime_2_a_newcomer_adjusts_and_the_one_in_the_session_does_not() {
    let mut net = Net::new();
    net.join(120.0, 0);
    net.press_play(0, true);
    net.run(1_000_000);
    // b plays out of phase before it turns Link on.
    let b = net.join(120.0, 7_000_000);
    net.node(b).app.beat = 1.3;
    net.node(b).app.playing = true;
    net.run(3_000_000);
    assert_eq!(net.session(0), net.session(b));
    assert!(net.nodes[0].app.nudges.is_empty(), "a never moves");
    assert!(!net.nodes[b].app.nudges.is_empty(), "b moves");
    let d = net.apart_ms(0, b, 4.0);
    assert!(d.abs() < 1.0, "{d} ms apart");
}

#[test]
fn startstopstate_1_and_2_starts_and_stops_cross_and_start_on_the_quantum() {
    for q in [1.0, 2.0, 4.0, 8.0] {
        let mut net = two(120.0, 120.0);
        for i in 0..2 {
            net.node(i).app.lock.quantum = q;
        }
        // A peer's start is followed, in phase at our quantum; so is its stop.
        net.press_play(0, true);
        net.run(1_000_000);
        assert!(
            net.nodes[1].app.playing,
            "quantum {q}: b followed a's start"
        );
        let d = net.off_ms(1, q);
        assert!(d.abs() < 1.0, "quantum {q}: b {d} ms off the session");
        net.press_play(0, false);
        net.run(300 * MS);
        assert!(!net.nodes[1].app.playing, "b followed a's stop");
        // Our own start and stop reach the peer.
        net.press_play(1, true);
        net.run(1_000_000);
        assert!(net.nodes[0].app.playing, "a followed b's start");
        assert!(net.apart_ms(0, 1, q).abs() < 1.0);
        net.press_play(1, false);
        net.run(300 * MS);
        assert!(!net.nodes[0].app.playing, "a followed b's stop");
    }
}

#[test]
fn quantum_each_ripple_lines_up_at_its_own() {
    // a at a quantum of 4, b of 8: both on the session's phase at their own quantum, so in
    // phase with each other at 4 (Link lines peers up at the quantum they share).
    let mut net = two(120.0, 120.0);
    net.node(1).app.lock.quantum = 8.0;
    net.press_play(0, true);
    net.run(1_500_000);
    assert!(net.off_ms(0, 4.0).abs() < 1.0);
    assert!(net.off_ms(1, 8.0).abs() < 1.0);
    assert!(net.apart_ms(0, 1, 4.0).abs() < 1.0);
    // A quantum changed while playing: realigned at the new one, without a stop.
    net.node(0).app.lock.quantum = 1.0;
    net.node(1).app.lock.quantum = 1.0;
    net.run(500 * MS);
    assert!(net.apart_ms(0, 1, 1.0).abs() < 1.0);
    assert!(net.nodes[0].app.playing && net.nodes[1].app.playing);
}

#[test]
fn peers_joining_and_leaving_keep_the_session_and_its_beat() {
    let mut net = two(120.0, 120.0);
    net.press_play(0, true);
    net.run(500 * MS);
    let c = net.join(110.0, -3_000_000);
    net.run(2_000_000);
    assert_eq!(net.session(c), net.session(0));
    assert!(same(net.nodes[c].app.bpm, 120.0));
    assert!(net.nodes[c].app.playing, "a third joins playing");
    assert_eq!(net.nodes[0].core.peers(), 2);
    let a_nudges = net.nodes[0].app.nudges.len();
    // c says ByeBye: a and b stay in the session, in phase, with no jump.
    let bye = net.nodes[c].core.bye();
    net.node(c).gone = true;
    let from = addr(c);
    for i in 0..2 {
        let now = net.nodes[i].now(net.t);
        let mut out = Vec::new();
        net.node(i).core.discovery(from, &bye, now, &mut out);
    }
    net.run(500 * MS);
    assert_eq!(net.session(0), net.session(1));
    assert_eq!(
        (net.nodes[0].core.peers(), net.nodes[1].core.peers()),
        (1, 1)
    );
    assert!(net.apart_ms(0, 1, 4.0).abs() < 1.0);
    // b drops off the network (no ByeBye): a times it out after its ttl and founds a fresh
    // session of its own that carries on the beat and the tempo.
    let before = {
        let n = &net.nodes[0];
        n.core.beats_at(n.now(net.t))
    };
    net.node(1).gone = true;
    net.run(7_000_000);
    let n = &net.nodes[0];
    assert_eq!(n.core.peers(), 0);
    assert_eq!(n.core.session, n.core.node, "its own session now");
    assert!(same(n.core.bpm(), 120.0));
    let after = n.core.beats_at(n.now(net.t));
    assert!(
        (after - before - 14.0).abs() < 0.01,
        "7 s at 120: {before} to {after}"
    );
    assert_eq!(n.app.nudges.len(), a_nudges, "a's beat never moved");
    assert!(n.app.playing, "and it plays on");
}

/// Two Ripples in one session with Arrangement Sync on.
fn arranged() -> Net {
    let mut net = two(120.0, 120.0);
    for i in 0..2 {
        net.node(i).core.arrange = true;
    }
    net
}

#[test]
fn arrangement_1_both_start_together_at_the_same_arrangement_beat_and_again_after_a_stop() {
    let mut net = arranged();
    // b sits at bar 9; a starts from bar 5: b goes to a's place and plays with it.
    net.jump(1, 32.0);
    net.jump(0, 16.0);
    net.press_play(0, true);
    net.run(1_000_000);
    assert!(net.nodes[1].app.playing);
    let (a, b) = (net.nodes[0].app.beat, net.nodes[1].app.beat);
    assert!(
        (a - b).abs() * 500.0 < 1.0,
        "the same arrangement beat: {a} {b}"
    );
    assert!((16.0..22.0).contains(&a), "from bar 5 on: {a}");
    // Stopped by b and started again by b: still at the same beat.
    net.press_play(1, false);
    net.run(300 * MS);
    assert!(!net.nodes[0].app.playing);
    net.press_play(1, true);
    net.run(1_000_000);
    assert!(net.nodes[0].app.playing);
    let (a, b) = (net.nodes[0].app.beat, net.nodes[1].app.beat);
    assert!((a - b).abs() * 500.0 < 1.0, "after the restart: {a} {b}");
}

#[test]
fn arrangement_2_a_jump_is_shared_at_once_without_a_restart() {
    let mut net = arranged();
    net.press_play(0, true);
    net.run(1_000_000);
    net.jump(0, 64.0);
    // Heard within the Alive's 50 ms pacing and the Locator's 5 ms look.
    net.run(100 * MS);
    let (a, b) = (net.nodes[0].app.beat, net.nodes[1].app.beat);
    // The jump lands in phase (the nearer way to the session's bar), near bar 17.
    assert!((62.0..66.5).contains(&b), "b jumped too: {b}");
    assert!((a - b).abs() * 500.0 < 1.0, "{a} {b}");
    assert!(
        net.nodes[0].app.playing && net.nodes[1].app.playing,
        "no restart"
    );
}

#[test]
fn tempo_only_shares_the_tempo_and_the_beat_but_not_starts_and_stops() {
    let mut net = two(120.0, 120.0);
    net.node(1).core.start_stop_sync = false;
    net.press_play(0, true);
    net.run(500 * MS);
    assert!(!net.nodes[1].app.playing, "a's start isn't followed");
    net.press_play(1, true);
    net.run(500 * MS);
    assert!(
        net.apart_ms(0, 1, 4.0).abs() < 1.0,
        "the beat still lines up"
    );
    net.press_play(1, false);
    net.run(500 * MS);
    assert!(net.nodes[0].app.playing, "b's stop isn't sent");
    net.set_tempo(0, 101.0);
    net.run(300 * MS);
    assert!(same(net.nodes[1].app.bpm, 101.0), "the tempo is shared");
}

#[test]
fn follow_only_follows_the_session_and_never_changes_it() {
    let mut net = arranged();
    net.node(1).core.set_follow_only(true, false, 0);
    // The session's tempo, start and place reach b.
    net.set_tempo(0, 126.0);
    net.jump(0, 8.0);
    net.press_play(0, true);
    net.run(1_000_000);
    let (a, b) = (&net.nodes[0].app, &net.nodes[1].app);
    assert!(same(b.bpm, 126.0));
    assert!(b.playing);
    assert!(
        (a.beat - b.beat).abs() * 500.0 < 1.0,
        "{} {}",
        a.beat,
        b.beat
    );
    // b's own tempo, stop and jump stay home.
    net.set_tempo(1, 90.0);
    net.run(300 * MS);
    assert_eq!(net.nodes[0].app.bpm, 126.0);
    assert!(same(net.nodes[0].core.bpm(), 126.0));
    net.jump(1, 40.0);
    net.run(300 * MS);
    assert!(
        net.nodes[0].app.beat < 20.0,
        "a stays: {}",
        net.nodes[0].app.beat
    );
    net.press_play(1, false);
    net.run(300 * MS);
    assert!(net.nodes[0].app.playing, "b's stop isn't sent");
    // a's stop still reaches it.
    net.press_play(1, true);
    net.press_play(0, false);
    net.run(300 * MS);
    assert!(!net.nodes[1].app.playing);
}

#[test]
fn follow_only_turned_on_brings_the_app_to_the_session() {
    // b in Tempo Only sat stopped while a played from bar 5.
    let mut net = arranged();
    net.node(1).core.start_stop_sync = false;
    net.jump(0, 16.0);
    net.press_play(0, true);
    net.run(1_000_000);
    assert!(!net.nodes[1].app.playing);
    // b goes to Arrangement and Follow Only: it is brought to a's tempo, place and transport.
    let t = net.t;
    let b = net.node(1);
    let now = b.now(t);
    b.core.start_stop_sync = true;
    b.core.set_follow_only(true, false, now);
    let ev = &b.core.events;
    assert!(ev
        .iter()
        .any(|e| matches!(e, Event::Tempo(b) if same(*b, 120.0))));
    let locate = ev.iter().position(|e| matches!(e, Event::Locate(_)));
    let play = ev.iter().position(|e| *e == Event::Playing(true));
    assert!(
        matches!((locate, play), (Some(l), Some(p)) if l < p),
        "{ev:?}"
    );
    net.run(500 * MS);
    let (a, b) = (net.nodes[0].app.beat, net.nodes[1].app.beat);
    assert!((a - b).abs() * 500.0 < 1.0, "{a} {b}");
    // Alone, or turned on again, it brings nothing.
    let b = net.node(1);
    b.core.events.clear();
    b.core.set_follow_only(true, true, now);
    assert!(b.core.events.is_empty());
    let mut solo = Core::new([9; 8], 120.0, 0, None);
    solo.set_follow_only(true, false, 0);
    assert!(solo.events.is_empty());
}
