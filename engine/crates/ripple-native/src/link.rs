//! Ableton Link for the desktop app: tempo and start/stop shared with the other Link apps on
//! the network (Live, Bitwig, phone apps), as Live's Link button does.
//!
//! Written for Ripple from the clean-room wire specification "link-wire-spec" by structuresound
//! (<https://github.com/structuresound/link-wire-spec>, spec text CC-BY-4.0; not affiliated with
//! Ableton), chapters 0 (encoding), 1 (discovery) and 2 (clock sync), and F. Goltz, "Ableton
//! Link: A technology to synchronize music software", Linux Audio Conference 2018. No code
//! from Ableton's Link library (GPL) or any other implementation was used. See THIRD_PARTY.md.
//!
//! What it does: one IPv4 gateway on the default interface; discovery (Alive, Response, ByeBye
//! on 224.76.78.75:20808); the measurement responder and initiator (ping/pong, median of the
//! offsets); session election and merging (the older session wins); timelines by beat origin;
//! start/stop by timestamp; founding a fresh session when the last peer goes. What it leaves
//! out: IPv6 gateways and several interfaces. Link Audio is Ripple's own ([`audio`]).
//!
//! **Arrangement Sync** (Live 13's name; [`Arrangement`], [`Locator`]): with it on, where the
//! arrangement is travels with the session too, so when one app starts or jumps to bar 5 the
//! others play from bar 5. It is an entry of Ripple's own (`rasy`) in the peer state: the
//! arrangement's beat that a session beat falls on, by timestamp as start/stop is. Live 13's
//! wire format for it isn't published (the clean-room spec doesn't cover it), so it syncs Ripple
//! with Ripple; other Link apps skip the entry, as the spec says unknown entries are skipped.
//!
//! **Phase** ([`PhaseLock`]), as Live's: the beat grid lines up with the session's at a quantum
//! of 1, 2, 4 or 8 beats (the bar, usually). With peers, the transport is moved into phase when
//! it starts (at once: the start jumps into the bar where the session is) and kept there while
//! it plays with small nudges ([`ripple_engine::Command::NudgePhase`], slewed and declicked).
//! Alone, the session's timeline follows the transport instead, so a newcomer lines up with us.
//! Times are the app's own clock ([`crate::audio::now_ns`]), the one the audio callbacks
//! stamp, so the session's beat and the engine's heard beat are read at the same instant.
//!
//! **Start Stop Sync** and **Follow Only** (Live's; [`Core::start_stop_sync`],
//! [`Core::set_follow_only`]): with Start Stop Sync off (Live 13's Tempo Only transport mode)
//! only the tempo and the beat are shared; the session's starts and stops are neither sent nor
//! followed. With Follow Only on, the app follows the session's tempo, transport (as its mode
//! has it) and arrangement but never changes them: its own tempo, starts, stops and jumps stay
//! home. The checks against Ableton's published Link test plan are in `link_testplan.rs`.
//!
//! The protocol's state is [`Core`], driven with explicit times and returning the datagrams to
//! send, so the tests run two peers without a network. [`Link`] runs it on a thread.

use ripple_engine::Status;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const GROUP: Ipv4Addr = Ipv4Addr::new(224, 76, 78, 75);
pub const PORT: u16 = 20808;
const DISCOVERY_MAGIC: &[u8; 8] = b"_asdp_v\x01";
const MEASURE_MAGIC: &[u8; 8] = b"_link_v\x01";
const ALIVE: u8 = 1;
const RESPONSE: u8 = 2;
const BYEBYE: u8 = 3;
const PING: u8 = 1;
const PONG: u8 = 2;
const TTL: u8 = 5;
const MAX_MESSAGE: usize = 512;

const TMLN: u32 = u32::from_be_bytes(*b"tmln");
const SESS: u32 = u32::from_be_bytes(*b"sess");
const STST: u32 = u32::from_be_bytes(*b"stst");
const MEP4: u32 = u32::from_be_bytes(*b"mep4");
const RASY: u32 = u32::from_be_bytes(*b"rasy");
const HT: u32 = u32::from_be_bytes(*b"__ht");
const GT: u32 = u32::from_be_bytes(*b"__gt");
const PGT: u32 = u32::from_be_bytes(*b"_pgt");

/// Microseconds.
const ALIVE_PERIOD: i64 = 250_000;
const ALIVE_SOONEST: i64 = 50_000;
const RETRY: i64 = 50_000;
const RETRIES: u32 = 5;
const SAMPLES: usize = 100;
const REMEASURE: i64 = 30_000_000;
const EPSILON: i64 = 500_000;

pub type Id = [u8; 8];

/// A fresh random NodeId (std's hasher keys are random per process; the time mixes in more).
pub fn random_id() -> Id {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    h.write_u32(std::process::id());
    h.finish().to_be_bytes()
}

/// µs per beat from bpm, clamped to Link's 20 to 999 bpm.
pub fn micros_per_beat(bpm: f64) -> i64 {
    (60e6 / bpm.clamp(20.0, 999.0)).round() as i64
}

/// bpm from µs per beat, clamped again (the µs encoding is lossy at the ends).
pub fn bpm_of(micros_per_beat: i64) -> f64 {
    (60e6 / micros_per_beat.max(1) as f64).clamp(20.0, 999.0)
}

/// A session's timeline: beats against ghost time (µs per beat, µbeats, ghost µs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeline {
    pub tempo: i64,
    pub beat_origin: i64,
    pub time_origin: i64,
}

impl Timeline {
    pub fn new(bpm: f64) -> Self {
        Self {
            tempo: micros_per_beat(bpm),
            beat_origin: 0,
            time_origin: 0,
        }
    }
    /// µbeats at ghost time g (rounded to nearest).
    pub fn beats(&self, g: i64) -> i64 {
        let d = (g - self.time_origin) as i128 * 1_000_000;
        self.beat_origin + div_round(d, self.tempo.max(1) as i128) as i64
    }
    /// Ghost time of µbeat b.
    pub fn ghost(&self, b: i64) -> i64 {
        let d = (b - self.beat_origin) as i128 * self.tempo as i128;
        self.time_origin + div_round(d, 1_000_000) as i64
    }
    /// The timeline after a tempo change at ghost time g: the beat stays where it is, and the
    /// beat origin grows (it is the timeline's priority).
    pub fn with_tempo(&self, bpm: f64, g: i64) -> Self {
        let b = self.beats(g).max(self.beat_origin + 1);
        Self {
            tempo: micros_per_beat(bpm),
            beat_origin: b,
            time_origin: self.ghost(b),
        }
    }
    fn encode(&self, out: &mut Vec<u8>) {
        for v in [self.tempo, self.beat_origin, self.time_origin] {
            out.extend_from_slice(&v.to_be_bytes());
        }
    }
    fn decode(v: &[u8]) -> Option<Self> {
        (v.len() == 24).then(|| Self {
            tempo: micros_per_beat(bpm_of(i64_at(v, 0))),
            beat_origin: i64_at(v, 8),
            time_origin: i64_at(v, 16),
        })
    }
}

fn div_round(n: i128, d: i128) -> i128 {
    let q = n / d;
    let r = n % d;
    if 2 * r.abs() >= d.abs() {
        q + n.signum() * d.signum()
    } else {
        q
    }
}

fn i64_at(v: &[u8], at: usize) -> i64 {
    i64::from_be_bytes(v[at..at + 8].try_into().unwrap())
}

/// The session's start/stop state: playing, at µbeat, at ghost time (the user's action).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartStop {
    pub playing: bool,
    pub beats: i64,
    pub timestamp: i64,
}

impl StartStop {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(self.playing as u8);
        out.extend_from_slice(&self.beats.to_be_bytes());
        out.extend_from_slice(&self.timestamp.to_be_bytes());
    }
    fn decode(v: &[u8]) -> Option<Self> {
        (v.len() == 17).then(|| Self {
            playing: v[0] != 0,
            beats: i64_at(v, 1),
            timestamp: i64_at(v, 9),
        })
    }
}

/// Arrangement Sync: the arrangement's beat `song` (µbeats from bar one) falls on the
/// session's beat `beats` (µbeats), as of ghost time `timestamp` (the user's start or jump).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arrangement {
    pub song: i64,
    pub beats: i64,
    pub timestamp: i64,
}

impl Arrangement {
    /// The arrangement's beat (µbeats) at session beat `beats` (µbeats).
    pub fn song_at(&self, beats: i64) -> i64 {
        self.song + (beats - self.beats)
    }
    /// The arrangement's beat less the session's: the same for two that agree.
    fn offset(&self) -> i64 {
        self.song - self.beats
    }
    fn encode(&self, out: &mut Vec<u8>) {
        for v in [self.song, self.beats, self.timestamp] {
            out.extend_from_slice(&v.to_be_bytes());
        }
    }
    fn decode(v: &[u8]) -> Option<Self> {
        (v.len() == 24).then(|| Self {
            song: i64_at(v, 0),
            beats: i64_at(v, 8),
            timestamp: i64_at(v, 16),
        })
    }
}

/// What a peer tells the others about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerState {
    pub timeline: Timeline,
    pub session: Id,
    pub start_stop: StartStop,
    pub endpoint: Option<SocketAddrV4>,
    /// Its arrangement against the session, when it has Arrangement Sync on.
    pub arrangement: Option<Arrangement>,
}

fn entry(out: &mut Vec<u8>, key: u32, value: impl FnOnce(&mut Vec<u8>)) {
    let at = out.len();
    out.extend_from_slice(&key.to_be_bytes());
    out.extend_from_slice(&[0; 4]);
    value(out);
    let size = (out.len() - at - 8) as u32;
    out[at + 4..at + 8].copy_from_slice(&size.to_be_bytes());
}

/// A payload container's entries (key, value); None if one runs past the end.
pub fn entries(mut p: &[u8]) -> Option<Vec<(u32, &[u8])>> {
    let mut out = Vec::new();
    while !p.is_empty() {
        if p.len() < 8 {
            return None;
        }
        let key = u32::from_be_bytes(p[0..4].try_into().unwrap());
        let size = u32::from_be_bytes(p[4..8].try_into().unwrap()) as usize;
        let value = p.get(8..8 + size)?;
        out.push((key, value));
        p = &p[8 + size..];
    }
    Some(out)
}

/// A discovery datagram: Alive or Response with the state, or ByeBye.
pub fn discovery(kind: u8, node: Id, state: Option<&PeerState>) -> Vec<u8> {
    let mut out = Vec::with_capacity(128);
    out.extend_from_slice(DISCOVERY_MAGIC);
    out.push(kind);
    out.push(if kind == BYEBYE { 0 } else { TTL });
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&node);
    if let Some(s) = state {
        entry(&mut out, TMLN, |o| s.timeline.encode(o));
        entry(&mut out, SESS, |o| o.extend_from_slice(&s.session));
        entry(&mut out, STST, |o| s.start_stop.encode(o));
        if let Some(e) = s.endpoint {
            entry(&mut out, MEP4, |o| {
                o.extend_from_slice(&e.ip().octets());
                o.extend_from_slice(&e.port().to_be_bytes());
            });
        }
        if let Some(a) = s.arrangement {
            entry(&mut out, RASY, |o| a.encode(o));
        }
    }
    out
}

/// A discovery datagram read: (kind, ttl seconds, sender, state for Alive and Response).
pub fn read_discovery(d: &[u8]) -> Option<(u8, u8, Id, Option<PeerState>)> {
    if d.len() < 20 || &d[0..8] != DISCOVERY_MAGIC || d[10..12] != [0, 0] {
        return None;
    }
    let (kind, ttl) = (d[8], d[9]);
    let node: Id = d[12..20].try_into().unwrap();
    if kind == BYEBYE {
        return Some((kind, ttl, node, None));
    }
    if kind != ALIVE && kind != RESPONSE {
        return None;
    }
    let mut s = PeerState {
        timeline: Timeline::new(120.0),
        session: [0; 8],
        start_stop: StartStop::default(),
        endpoint: None,
        arrangement: None,
    };
    for (key, v) in entries(&d[20..])? {
        match key {
            TMLN => s.timeline = Timeline::decode(v)?,
            SESS => s.session = v.try_into().ok()?,
            STST => s.start_stop = StartStop::decode(v)?,
            MEP4 if v.len() == 6 => {
                let ip = Ipv4Addr::new(v[0], v[1], v[2], v[3]);
                s.endpoint = Some(SocketAddrV4::new(ip, u16::from_be_bytes([v[4], v[5]])));
            }
            MEP4 => return None,
            RASY => s.arrangement = Arrangement::decode(v),
            _ => {}
        }
    }
    Some((kind, ttl, node, Some(s)))
}

/// A ping: host time now, and the last pong's ghost time once there was one.
pub fn ping(ht: i64, pgt: Option<i64>) -> Vec<u8> {
    let mut out = Vec::with_capacity(41);
    out.extend_from_slice(MEASURE_MAGIC);
    out.push(PING);
    entry(&mut out, HT, |o| o.extend_from_slice(&ht.to_be_bytes()));
    if let Some(p) = pgt {
        entry(&mut out, PGT, |o| o.extend_from_slice(&p.to_be_bytes()));
    }
    out
}

/// The answer to a ping (its payload, at most 32 bytes, echoed after ours); None otherwise.
pub fn pong(d: &[u8], session: Id, gt: i64) -> Option<Vec<u8>> {
    if d.len() < 9 || &d[0..8] != MEASURE_MAGIC || d[8] != PING || d.len() - 9 > 32 {
        return None;
    }
    let mut out = Vec::with_capacity(73);
    out.extend_from_slice(MEASURE_MAGIC);
    out.push(PONG);
    entry(&mut out, SESS, |o| o.extend_from_slice(&session));
    entry(&mut out, GT, |o| o.extend_from_slice(&gt.to_be_bytes()));
    out.extend_from_slice(&d[9..]);
    Some(out)
}

/// A pong read: (session, ghost time, echoed host time, echoed previous ghost time).
pub fn read_pong(d: &[u8]) -> Option<(Id, i64, i64, i64)> {
    if d.len() < 9 || &d[0..8] != MEASURE_MAGIC || d[8] != PONG {
        return None;
    }
    let (mut sess, mut gt, mut ht, mut pgt) = (None, 0, 0, 0);
    for (key, v) in entries(&d[9..])? {
        let n = || v.try_into().ok().map(i64::from_be_bytes);
        match key {
            SESS => sess = Some(v.try_into().ok()?),
            GT => gt = n()?,
            HT => ht = n()?,
            PGT => pgt = n()?,
            _ => {}
        }
    }
    Some((sess?, gt, ht, pgt))
}

/// The offset samples (ghost minus host, µs) one pong gives, received at host time `now`.
pub fn samples(now: i64, gt: i64, pht: i64, pgt: i64, out: &mut Vec<f64>) {
    if gt != 0 && pht != 0 {
        out.push(gt as f64 - (now + pht) as f64 / 2.0);
        if pgt != 0 {
            out.push((gt + pgt) as f64 / 2.0 - pht as f64);
        }
    }
}

pub fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// Whether to leave our session for one measured at `g_new` (our ghost time now is `g_cur`):
/// the older session (greater ghost time) wins; the lesser id breaks a near tie.
pub fn should_join(g_new: i64, g_cur: i64, new: Id, cur: Id) -> bool {
    let d = g_new - g_cur;
    d > EPSILON || (d.abs() < EPSILON && new < cur)
}

/// Where a datagram goes: multicast, or unicast from the discovery or measurement socket.
#[derive(Debug, PartialEq, Eq)]
pub enum Out {
    Multicast(Vec<u8>),
    Discovery(SocketAddr, Vec<u8>),
    Measure(SocketAddr, Vec<u8>),
}

/// For the page: the session's tempo or start/stop moved, or (Arrangement Sync) the
/// arrangement is to play from this beat (quarter notes from bar one) now.
#[derive(Debug, PartialEq)]
pub enum Event {
    Tempo(f64),
    Playing(bool),
    Locate(f64),
}

#[derive(Clone, Copy, Debug)]
struct Peer {
    state: PeerState,
    until: i64,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Purpose {
    Join,
    Remeasure,
}

struct Measurement {
    session: Id,
    purpose: Purpose,
    samples: Vec<f64>,
    retries: u32,
    target: SocketAddr,
    deadline: i64,
}

/// Where `beats` falls in a bar of `quantum` beats: 0 up to `quantum`.
pub fn phase(beats: f64, quantum: f64) -> f64 {
    beats.rem_euclid(quantum.max(1e-9))
}

/// How far (in beats) to move a transport at `app` beats so its phase at `quantum` matches a
/// session at `session` beats: the nearer way, from -quantum/2 up to quantum/2.
pub fn phase_offset(session: f64, app: f64, quantum: f64) -> f64 {
    let q = quantum.max(1e-9);
    let d = (session - app).rem_euclid(q);
    if d >= q / 2.0 {
        d - q
    } else {
        d
    }
}

/// The quanta Live offers for Link; anything else becomes 4.
pub fn quantum_of(q: f64) -> f64 {
    if [1.0, 2.0, 4.0, 8.0].contains(&q) {
        q
    } else {
        4.0
    }
}

/// One Link peer's state. Times are this host's µs; ghost = host + `intercept`.
pub struct Core {
    pub node: Id,
    pub session: Id,
    intercept: i64,
    pub timeline: Timeline,
    pub start_stop: StartStop,
    endpoint: Option<SocketAddrV4>,
    peers: HashMap<Id, Peer>,
    /// Foreign sessions measured or being measured: their ghost offset once known.
    known: HashMap<Id, Option<i64>>,
    measuring: Option<Measurement>,
    last_alive: i64,
    changed: bool,
    remeasure_at: i64,
    pub events: Vec<Event>,
    /// Arrangement Sync on: the arrangement is shared ([`Core::set_arrangement`]) and
    /// followed ([`Event::Locate`]).
    pub arrange: bool,
    /// The session's arrangement as last set or heard.
    pub arrangement: Option<Arrangement>,
    /// Start Stop Sync (on unless set): the app's starts and stops go to the session, and the
    /// session's come back as [`Event::Playing`]. Off is Live 13's Tempo Only mode.
    pub start_stop_sync: bool,
    /// Follow Only ([`Core::set_follow_only`]): the app follows the session and never leads it.
    pub follow_only: bool,
}

impl Core {
    /// A fresh session founded now at this tempo, measured at `endpoint`.
    pub fn new(node: Id, bpm: f64, now: i64, endpoint: Option<SocketAddrV4>) -> Self {
        Self {
            node,
            session: node,
            intercept: -now,
            timeline: Timeline::new(bpm),
            start_stop: StartStop::default(),
            endpoint,
            peers: HashMap::new(),
            known: HashMap::new(),
            measuring: None,
            last_alive: i64::MIN / 2,
            changed: true,
            remeasure_at: i64::MAX,
            events: Vec::new(),
            arrange: false,
            arrangement: None,
            start_stop_sync: true,
            follow_only: false,
        }
    }

    /// Follow Only on or off, as Live 13's button. Turned on in a session with others, the app
    /// is brought to the session at once: its tempo, and (with Start Stop Sync) its transport
    /// and (with Arrangement Sync) its place, where the app (`app_playing`) differs.
    pub fn set_follow_only(&mut self, on: bool, app_playing: bool, now: i64) {
        let was = std::mem::replace(&mut self.follow_only, on);
        if !on || was || self.peers() == 0 {
            return;
        }
        self.events.push(Event::Tempo(self.bpm()));
        let playing = self.start_stop.playing;
        if self.start_stop_sync && playing != app_playing {
            if let Some(a) = self.arrangement.filter(|_| self.arrange && playing) {
                let at = a.song_at(self.timeline.beats(self.ghost(now)));
                self.events.push(Event::Locate(at as f64 / 1e6));
            }
            self.events.push(Event::Playing(playing));
        }
    }

    pub fn ghost(&self, now: i64) -> i64 {
        now + self.intercept
    }
    pub fn bpm(&self) -> f64 {
        bpm_of(self.timeline.tempo)
    }
    /// Other peers in our session.
    pub fn peers(&self) -> usize {
        self.peers
            .values()
            .filter(|p| p.state.session == self.session)
            .count()
    }
    fn state(&self) -> PeerState {
        PeerState {
            timeline: self.timeline,
            session: self.session,
            start_stop: self.start_stop,
            endpoint: self.endpoint,
            arrangement: self.arrangement.filter(|_| self.arrange),
        }
    }
    pub fn bye(&self) -> Vec<u8> {
        discovery(BYEBYE, self.node, None)
    }

    /// The session's beat at host time `now` (beats, not µbeats).
    pub fn beats_at(&self, now: i64) -> f64 {
        self.timeline.beats(self.ghost(now)) as f64 / 1e6
    }

    /// Alone in the session: moves its timeline (forward, by less than a quantum) so its phase
    /// at `quantum` is the app's at `app` beats now. The beat origin only grows, as the
    /// timeline's priority wants.
    pub fn align_to(&mut self, app: f64, quantum: f64, now: i64) {
        let g = self.ghost(now);
        let at = self.timeline.beats(g);
        let ahead = (app - at as f64 / 1e6).rem_euclid(quantum.max(1e-9));
        let by = (ahead * 1e6).round() as i64;
        if by == 0 || by == (quantum * 1e6).round() as i64 {
            return;
        }
        self.timeline = Timeline {
            tempo: self.timeline.tempo,
            beat_origin: at.max(self.timeline.beat_origin) + by,
            time_origin: g,
        };
        self.changed = true;
    }

    /// Arrangement Sync: the app's arrangement is at beat `song` (quarter notes from bar one)
    /// now, after its own start or jump; the session hears it and the others follow.
    pub fn set_arrangement(&mut self, song: f64, now: i64) {
        if self.follow_only {
            return;
        }
        let g = self.ghost(now);
        let last = self.arrangement.map_or(i64::MIN / 2, |a| a.timestamp);
        self.arrangement = Some(Arrangement {
            song: (song * 1e6).round() as i64,
            beats: self.timeline.beats(g),
            timestamp: g.max(last + 1),
        });
        self.changed = true;
    }

    /// Arrangement Sync: takes a peer's newer arrangement; while the session plays, the app is
    /// to play from where it puts the arrangement now (unless it already agrees).
    fn adopt(&mut self, a: Arrangement, playing: bool, now: i64) {
        if self.arrangement.is_some_and(|m| m.timestamp >= a.timestamp) {
            return;
        }
        let moved = self
            .arrangement
            .is_none_or(|m| (m.offset() - a.offset()).abs() > 15_625); // a 64th note
        self.arrangement = Some(a);
        if self.arrange && self.start_stop_sync && playing && moved {
            let at = a.song_at(self.timeline.beats(self.ghost(now)));
            self.events.push(Event::Locate(at as f64 / 1e6));
        }
    }

    /// The app's tempo changed.
    pub fn set_tempo(&mut self, bpm: f64, now: i64) {
        if self.follow_only {
            return;
        }
        if micros_per_beat(bpm) != self.timeline.tempo {
            self.timeline = self.timeline.with_tempo(bpm, self.ghost(now));
            self.changed = true;
        }
    }
    /// The app's transport started or stopped.
    pub fn set_playing(&mut self, playing: bool, now: i64) {
        if self.follow_only || !self.start_stop_sync {
            return;
        }
        let g = self.ghost(now);
        self.start_stop = StartStop {
            playing,
            beats: self.timeline.beats(g),
            timestamp: g.max(self.start_stop.timestamp + 1),
        };
        self.changed = true;
    }

    /// A datagram on the discovery sockets (multicast or our unicast replies).
    pub fn discovery(&mut self, from: SocketAddr, d: &[u8], now: i64, out: &mut Vec<Out>) {
        let Some((kind, ttl, node, state)) = read_discovery(d) else {
            return;
        };
        if node == self.node {
            return;
        }
        if kind == ALIVE {
            out.push(Out::Discovery(
                from,
                discovery(RESPONSE, self.node, Some(&self.state())),
            ));
        }
        match state {
            None => self.lose(node, now),
            Some(state) => {
                let until = now + ttl as i64 * 1_000_000 + 1_000_000;
                self.peers.insert(node, Peer { state, until });
                self.heard(node, state, now, out);
            }
        }
    }

    fn heard(&mut self, node: Id, s: PeerState, now: i64, out: &mut Vec<Out>) {
        if s.session == self.session {
            if let Some(a) = s.arrangement {
                // Before start/stop: an app told to start finds its place first.
                self.adopt(a, s.start_stop.playing, now);
            }
            if s.timeline.beat_origin > self.timeline.beat_origin {
                if s.timeline.tempo != self.timeline.tempo {
                    self.events.push(Event::Tempo(bpm_of(s.timeline.tempo)));
                }
                self.timeline = s.timeline;
                self.changed = true;
            }
            if s.start_stop.timestamp > self.start_stop.timestamp {
                if self.start_stop_sync && s.start_stop.playing != self.start_stop.playing {
                    self.events.push(Event::Playing(s.start_stop.playing));
                }
                self.start_stop = s.start_stop;
                self.changed = true;
            }
        } else if !self.known.contains_key(&s.session) && self.measuring.is_none() {
            // A session we have not met: measure it (its founder if we see it).
            let target = self
                .peers
                .get(&s.session)
                .and_then(|p| p.state.endpoint)
                .or(s.endpoint);
            let _ = node;
            if let Some(t) = target {
                self.known.insert(s.session, None);
                self.measure(s.session, Purpose::Join, t.into(), now, out);
            }
        }
    }

    fn measure(
        &mut self,
        session: Id,
        purpose: Purpose,
        target: SocketAddr,
        now: i64,
        out: &mut Vec<Out>,
    ) {
        out.push(Out::Measure(target, ping(now, None)));
        self.measuring = Some(Measurement {
            session,
            purpose,
            samples: Vec::with_capacity(SAMPLES + 2),
            retries: 0,
            target,
            deadline: now + RETRY,
        });
    }

    /// A datagram on the measurement socket: a ping to answer or a pong for our measurement.
    pub fn measurement(&mut self, from: SocketAddr, d: &[u8], now: i64, out: &mut Vec<Out>) {
        if let Some(p) = pong(d, self.session, self.ghost(now)) {
            out.push(Out::Measure(from, p));
            return;
        }
        let Some((sess, gt, ht, pgt)) = read_pong(d) else {
            return;
        };
        let Some(m) = self.measuring.as_mut() else {
            return;
        };
        if sess != m.session {
            return self.measured(None, now);
        }
        samples(now, gt, ht, pgt, &mut m.samples);
        if m.samples.len() > SAMPLES {
            let offset = median(&mut m.samples).round() as i64;
            return self.measured(Some(offset), now);
        }
        m.deadline = now + RETRY;
        out.push(Out::Measure(from, ping(now, Some(gt))));
    }

    fn measured(&mut self, offset: Option<i64>, now: i64) {
        let Some(m) = self.measuring.take() else {
            return;
        };
        match (m.purpose, offset) {
            (Purpose::Remeasure, Some(o)) if m.session == self.session => {
                self.intercept = o;
                self.remeasure_at = now + REMEASURE;
            }
            (Purpose::Remeasure, _) => self.remeasure_at = now + REMEASURE,
            (Purpose::Join, None) => {
                self.known.remove(&m.session);
            }
            (Purpose::Join, Some(o)) => {
                self.known.insert(m.session, Some(o));
                if should_join(now + o, self.ghost(now), m.session, self.session) {
                    self.join(m.session, o, now);
                }
            }
        }
    }

    fn join(&mut self, session: Id, offset: i64, now: i64) {
        let old = self.session;
        self.known.insert(old, Some(self.intercept));
        self.session = session;
        self.intercept = offset;
        // The session's timeline: the greatest beat origin its members gossip.
        if let Some(t) = self
            .peers
            .values()
            .filter(|p| p.state.session == session)
            .map(|p| p.state.timeline)
            .max_by_key(|t| t.beat_origin)
        {
            if t.tempo != self.timeline.tempo {
                self.events.push(Event::Tempo(bpm_of(t.tempo)));
            }
            self.timeline = t;
        }
        self.start_stop = StartStop::default();
        let newest = self
            .peers
            .values()
            .filter(|p| p.state.session == session)
            .map(|p| p.state.start_stop)
            .max_by_key(|s| s.timestamp)
            .filter(|s| s.timestamp != 0);
        // The session's arrangement (the newest its members gossip), before its start/stop.
        self.arrangement = None;
        if let Some(a) = self
            .peers
            .values()
            .filter(|p| p.state.session == session)
            .filter_map(|p| p.state.arrangement)
            .max_by_key(|a| a.timestamp)
        {
            self.adopt(a, newest.is_some_and(|s| s.playing), now);
        }
        if let Some(s) = newest {
            self.start_stop = s;
            if self.start_stop_sync {
                self.events.push(Event::Playing(s.playing));
            }
        }
        self.changed = true;
        self.remeasure_at = now + REMEASURE;
    }

    fn lose(&mut self, node: Id, now: i64) {
        let Some(p) = self.peers.remove(&node) else {
            return;
        };
        if p.state.session == self.session && self.peers() == 0 {
            // The last of the session went: a fresh one of our own, carrying on the beat.
            let g = self.ghost(now);
            let beat = self.timeline.beats(g);
            self.node = random_id();
            self.session = self.node;
            self.intercept = -now;
            self.timeline = Timeline {
                tempo: self.timeline.tempo,
                beat_origin: beat,
                time_origin: 0,
            };
            self.start_stop = StartStop::default();
            self.arrangement = None;
            self.known.clear();
            self.measuring = None;
            self.remeasure_at = i64::MAX;
            self.changed = true;
        }
    }

    /// Timers: peers timing out, measurement retries, re-measuring, the Alive.
    pub fn tick(&mut self, now: i64, out: &mut Vec<Out>) {
        let gone: Vec<Id> = self
            .peers
            .iter()
            .filter(|(_, p)| p.until < now)
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.lose(id, now);
        }
        if let Some(m) = self.measuring.as_mut() {
            if now > m.deadline {
                if m.retries >= RETRIES {
                    self.measured(None, now);
                } else {
                    m.retries += 1;
                    m.deadline = now + RETRY;
                    out.push(Out::Measure(m.target, ping(now, None)));
                }
            }
        }
        if self.measuring.is_none() && self.session != self.node && now >= self.remeasure_at {
            let target = self
                .peers
                .get(&self.session)
                .or_else(|| {
                    self.peers
                        .values()
                        .find(|p| p.state.session == self.session)
                })
                .and_then(|p| p.state.endpoint);
            match target {
                Some(t) => self.measure(self.session, Purpose::Remeasure, t.into(), now, out),
                None => self.remeasure_at = now + REMEASURE,
            }
        }
        let since = now - self.last_alive;
        if since >= ALIVE_PERIOD || (self.changed && since >= ALIVE_SOONEST) {
            out.push(Out::Multicast(discovery(
                ALIVE,
                self.node,
                Some(&self.state()),
            )));
            self.last_alive = now;
            self.changed = false;
        }
    }
}

/// Keeps the transport in phase with the session ([`Core`]) at a quantum. Pure: driven with
/// the engine's heard beat and tempo, it returns the nudges (frames) to send.
#[derive(Debug, Clone)]
pub struct PhaseLock {
    pub quantum: f64,
    /// No nudge before this host time (µs): the last one is still being applied.
    hold_until: i64,
    playing: bool,
}

/// Errors under this many frames (0.25 ms) are left alone.
const PHASE_DEADBAND: f64 = 12.0;
/// A nudge settles in the engine and comes back in its beat within this long (µs).
const PHASE_SETTLE: i64 = 60_000;

impl Default for PhaseLock {
    fn default() -> Self {
        Self {
            quantum: 4.0,
            hold_until: i64::MIN,
            playing: false,
        }
    }
}

impl PhaseLock {
    /// One look at host time `now`: `app` is the engine's heard beat and its bpm while the
    /// transport rolls (`None` when stopped). Returns the frames to nudge it by (0 for none).
    pub fn step(&mut self, core: &mut Core, now: i64, app: Option<(f64, f64)>) -> i64 {
        let Some((beat, bpm)) = app else {
            self.playing = false;
            return 0;
        };
        let started = !self.playing;
        self.playing = true;
        if core.peers() == 0 {
            // Alone: the session follows us.
            core.align_to(beat, self.quantum, now);
            return 0;
        }
        if !started && now < self.hold_until {
            return 0;
        }
        let mut off = phase_offset(core.beats_at(now), beat, self.quantum);
        if started && beat + off < 0.0 {
            // On start, into the bar rather than back before the top. (Otherwise the nearer
            // way: a start a hair behind the session, as after a locate, isn't a bar late.)
            off += self.quantum;
        }
        let frames = off * 60.0 * ripple_engine::SAMPLE_RATE as f64 / bpm.max(1.0);
        if frames.abs() < PHASE_DEADBAND {
            return 0;
        }
        // Small nudges slew (a frame every 64): wait for them to land before looking again.
        let frames = frames.round() as i64;
        let slew = ripple_engine::nudge_frames(frames) as i64 * 1_000_000
            / ripple_engine::SAMPLE_RATE as i64;
        self.hold_until = now + PHASE_SETTLE + slew;
        frames
    }
}

/// Arrangement Sync's ears on the app: notices its own starts and jumps while it plays, so
/// [`Core::set_arrangement`] tells the session, and not the phase lock's nudges or the locates
/// the session asked for. Pure: driven with the app's heard beat, the session's beat and the
/// nudges sent.
#[derive(Debug, Clone, Default)]
pub struct Locator {
    /// The app's beat less the session's when last judged (nudges sent since included); none
    /// until the first look after a start or a locate has settled.
    off: Option<f64>,
    /// Nothing is judged before this host time (µs): a nudge or a locate is landing.
    hold_until: i64,
    /// The transport rolls (as last seen).
    rolling: bool,
    /// It started and hasn't told the session yet (it waits for the start's nudge to land).
    starting: bool,
    /// The next start or settle is one the session asked for.
    quiet: bool,
}

/// A move of the app's beat against the session's larger than this (beats) is a jump.
const JUMP: f64 = 0.25;
/// How long a locate the session asked for takes to land in the engine (µs).
const LOCATE_SETTLE: i64 = 400_000;

impl Locator {
    /// One look at host time `now`: the app's heard beat while it rolls (`None` stopped), the
    /// session's beat, and the beats the phase lock just nudged it by (landing within `settle`
    /// µs). Returns the app's beat to tell the session ([`Core::set_arrangement`]) after its
    /// own start (`own`: not one the session asked for) or jump.
    pub fn step(
        &mut self,
        now: i64,
        app: Option<f64>,
        session: f64,
        nudged: f64,
        settle: i64,
        own: bool,
    ) -> Option<f64> {
        let Some(beat) = app else {
            self.rolling = false;
            self.starting = false;
            self.off = None;
            return None;
        };
        if !self.rolling {
            self.rolling = true;
            self.starting = own && !std::mem::take(&mut self.quiet);
            self.off = None;
        }
        if nudged != 0.0 {
            self.hold_until = self.hold_until.max(now + settle);
        }
        if now < self.hold_until {
            // Landing: judged once it has, against where the nudges take it.
            self.off = self.off.map(|o| o + nudged);
            return None;
        }
        let off = beat - session;
        let Some(was) = self.off.replace(off) else {
            // Settled after a start or a locate: told if it was the app's own start.
            self.quiet = false;
            return std::mem::take(&mut self.starting).then_some(beat);
        };
        ((off - (was + nudged)).abs() > JUMP).then_some(beat)
    }

    /// The session asked the app to play from elsewhere (and maybe to start): not the app's
    /// own move.
    pub fn asked(&mut self, now: i64) {
        self.hold_until = self.hold_until.max(now + LOCATE_SETTLE);
        self.off = None;
        self.starting = false;
        self.quiet = true;
    }
}

/// What the page sees, and asks for.
#[derive(Default)]
struct Shared {
    quantum: f64,
    /// Frames of phase nudge for the engine, taken by [`Link::take_nudge`].
    nudge: i64,
    /// The session's phase at the quantum, and the transport's distance from it (ms), for the
    /// page.
    phase: f64,
    off_ms: f64,
    tempo: Option<f64>,
    bpm: f64,
    /// Arrangement Sync on.
    arrange: bool,
    /// Start Stop Sync on (off: Tempo Only), and Follow Only ([`Core`]'s).
    start_stop: bool,
    follow_only: bool,
    peers: usize,
    error: Option<String>,
    events: Vec<Value>,
    /// Link Audio: sending our master (as this name), the channel we play, and what the page
    /// sees of it ([`audio`]).
    audio_send: bool,
    audio_name: String,
    audio_from: Option<Id>,
    audio_status: Value,
}

/// Link on its own thread, following the engine's transport ([`Status::playing`]).
pub struct Link {
    status: Arc<Status>,
    audio: Option<Arc<crate::audio::Shared>>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Link {
    /// Link for the engine whose transport `status` reports; with `audio` (the callbacks'
    /// clock) it keeps the phase too.
    pub fn new(status: Arc<Status>, audio: Option<Arc<crate::audio::Shared>>) -> Self {
        Self {
            status,
            audio,
            shared: Arc::new(Mutex::new(Shared {
                bpm: 120.0,
                quantum: 4.0,
                start_stop: true,
                audio_name: "Ripple Workspace".into(),
                ..Default::default()
            })),
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }

    pub fn enabled(&self) -> bool {
        self.thread.is_some()
    }

    /// Link on (a fresh session of our own, joining any on the network) or off (ByeBye).
    pub fn set_enabled(&mut self, on: bool) {
        if on == self.enabled() {
            return;
        }
        if let Some(t) = self.thread.take() {
            self.stop.store(true, Ordering::Relaxed);
            let _ = t.join();
            if let Ok(mut s) = self.shared.lock() {
                s.peers = 0;
            }
            return;
        }
        self.stop = Arc::new(AtomicBool::new(false));
        let (status, shared, stop) = (self.status.clone(), self.shared.clone(), self.stop.clone());
        let audio = self.audio.clone();
        self.thread = std::thread::Builder::new()
            .name("link".into())
            .spawn(move || {
                if let Err(e) = run(status, audio, shared.clone(), stop) {
                    if let Ok(mut s) = shared.lock() {
                        s.error = Some(e.to_string());
                    }
                }
            })
            .ok();
    }

    /// The song's tempo, for the session.
    pub fn set_tempo(&mut self, bpm: f64) {
        if let Ok(mut s) = self.shared.lock() {
            if bpm.is_finite() && bpm > 0.0 {
                s.tempo = Some(bpm);
                if self.thread.is_none() {
                    s.bpm = bpm;
                }
            }
        }
    }

    /// Arrangement Sync on or off: the arrangement's place shared with the session.
    pub fn set_arrange(&mut self, on: bool) {
        if let Ok(mut s) = self.shared.lock() {
            s.arrange = on;
        }
    }

    /// Start Stop Sync on (as it is unless set) or off (Live 13's Tempo Only mode).
    pub fn set_start_stop(&mut self, on: bool) {
        if let Ok(mut s) = self.shared.lock() {
            s.start_stop = on;
        }
    }

    /// Follow Only on or off: the app follows the session and never changes it.
    pub fn set_follow_only(&mut self, on: bool) {
        if let Ok(mut s) = self.shared.lock() {
            s.follow_only = on;
        }
    }

    /// The quantum the beat lines up at (1, 2, 4 or 8 beats).
    pub fn set_quantum(&mut self, q: f64) {
        if let Ok(mut s) = self.shared.lock() {
            s.quantum = quantum_of(q);
        }
    }

    /// Link Audio: send our master as `name` or not, and play `from`'s channel (a node id as
    /// [`audio::id_text`] writes it; empty for none). Each is left as it is when missing.
    pub fn set_audio(&mut self, send: Option<bool>, name: Option<&str>, from: Option<&str>) {
        if let Ok(mut s) = self.shared.lock() {
            if let Some(on) = send {
                s.audio_send = on;
            }
            if let Some(n) = name.map(str::trim).filter(|n| !n.is_empty()) {
                s.audio_name = n.chars().take(40).collect();
            }
            if let Some(f) = from {
                s.audio_from = audio::id_of(f);
            }
        }
    }

    /// Frames to nudge the transport by since last asked ([`PhaseLock`]).
    pub fn take_nudge(&self) -> i64 {
        self.shared
            .lock()
            .map(|mut s| std::mem::take(&mut s.nudge))
            .unwrap_or(0)
    }

    /// What moved since last asked, for the page: `{ type: 'link', bpm?, playing?, locate? }`.
    pub fn take_events(&self) -> Vec<Value> {
        self.shared
            .lock()
            .map(|mut s| std::mem::take(&mut s.events))
            .unwrap_or_default()
    }

    pub fn status(&self) -> Value {
        let s = self.shared.lock();
        match s {
            Ok(s) => {
                let mut audio = s.audio_status.clone();
                if !audio.is_object() {
                    audio = json!({ "channels": [], "listeners": 0 });
                }
                audio["send"] = json!(s.audio_send);
                audio["name"] = json!(s.audio_name);
                audio["from"] = json!(s.audio_from.as_ref().map(audio::id_text));
                json!({ "enabled": self.enabled(), "peers": s.peers, "bpm": s.bpm, "error": s.error,
                    "quantum": s.quantum, "phase": s.phase, "offMs": s.off_ms, "arrange": s.arrange,
                    "startStop": s.start_stop, "followOnly": s.follow_only, "audio": audio })
            }
            Err(_) => json!({ "enabled": self.enabled() }),
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.set_enabled(false);
    }
}

/// The address other hosts reach us at (the interface the multicast route leaves by).
fn local_ip() -> Ipv4Addr {
    UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|s| {
            s.connect((GROUP, PORT))?;
            s.local_addr()
        })
        .ok()
        .and_then(|a| match a.ip() {
            std::net::IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
            _ => None,
        })
        .unwrap_or(Ipv4Addr::LOCALHOST)
}

/// The multicast listener, sharing the port with any other Link app on this computer.
fn listener() -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)).into())?;
    s.join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED)?;
    s.set_multicast_loop_v4(true)?;
    s.set_nonblocking(true)?;
    Ok(s.into())
}

fn run(
    status: Arc<Status>,
    audio: Option<Arc<crate::audio::Shared>>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
) -> std::io::Result<()> {
    let listen = listener()?;
    let talk = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    talk.set_multicast_loop_v4(true)?;
    talk.set_multicast_ttl_v4(1)?;
    talk.set_nonblocking(true)?;
    let measure = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    measure.set_read_timeout(Some(Duration::from_millis(1)))?;
    let endpoint = SocketAddrV4::new(local_ip(), measure.local_addr()?.port());
    // Link Audio's socket: announces go to the group from it, so peers know where to ask.
    let aud = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    aud.set_multicast_loop_v4(true)?;
    aud.set_multicast_ttl_v4(1)?;
    aud.set_nonblocking(true)?;

    // The app's clock, which the audio callbacks stamp too (see the module's notes on phase).
    let now = || crate::audio::now_ns() as i64 / 1000 + 1_000_000;
    let mut lock = PhaseLock::default();
    let mut locator = Locator::default();
    // Whether the transport's last start was the app's own (not one the session asked for).
    let mut own = true;
    let mut next_look = 0;
    let bpm = shared
        .lock()
        .map(|s| s.tempo.unwrap_or(s.bpm))
        .unwrap_or(120.0);
    let mut core = Core::new(random_id(), bpm, now(), Some(endpoint));
    let mut playing = status.playing();
    // A start or stop the session asked for, which the engine's change should not echo.
    let mut asked: Option<bool> = None;
    let mut out = Vec::new();
    let mut buf = [0u8; MAX_MESSAGE];
    let group: SocketAddr = (GROUP, PORT).into();
    let mut link_audio = LinkAudio::new(core.node);
    while !stop.load(Ordering::Relaxed) {
        if let Ok((n, from)) = measure.recv_from(&mut buf) {
            core.measurement(from, &buf[..n], now(), &mut out);
        }
        for s in [&listen, &talk] {
            while let Ok((n, from)) = s.recv_from(&mut buf) {
                if buf[..n].starts_with(audio::MAGIC) {
                    link_audio.heard(from, &buf[..n], &core, now());
                } else {
                    core.discovery(from, &buf[..n], now(), &mut out);
                }
            }
        }
        link_audio.step(&aud, group, &core, audio.as_deref(), &shared, now());
        // The modes first: a tempo sent with Follow Only just on stays home.
        let (arrange, start_stop, follow_only) = shared
            .lock()
            .map(|s| (s.arrange, s.start_stop, s.follow_only))
            .unwrap_or((false, true, false));
        core.arrange = arrange;
        core.start_stop_sync = start_stop;
        core.set_follow_only(follow_only, playing, now());
        if let Some(bpm) = shared.lock().ok().and_then(|mut s| s.tempo.take()) {
            core.set_tempo(bpm, now());
        }
        let p = status.playing();
        if p != playing {
            playing = p;
            let was_asked = asked.take() == Some(p);
            own = !was_asked;
            if !was_asked && p != core.start_stop.playing {
                core.set_playing(p, now());
            }
        }
        // The phase, every 5 ms.
        let mut nudge = 0;
        let t = now();
        if t >= next_look {
            next_look = t + 5_000;
            lock.quantum = shared.lock().map(|s| s.quantum).unwrap_or(4.0);
            let app = audio.as_ref().and_then(|a| {
                let point = a.clock.read()?;
                let late = a.out_latency_ns.load(Ordering::Relaxed) as i64;
                let (rolling, beat) =
                    crate::clock::beat_now(&status, &point, crate::audio::now_ns(), late);
                rolling.then(|| (beat, status.beat().2))
            });
            nudge = lock.step(&mut core, t, app);
            // Arrangement Sync: the app's own start or jump tells the session where it is.
            if core.arrange {
                let bpm = app.map_or(120.0, |a| a.1).max(1.0);
                let nudged = nudge as f64 * bpm / (60.0 * ripple_engine::SAMPLE_RATE as f64);
                let settle = PHASE_SETTLE
                    + ripple_engine::nudge_frames(nudge) as i64 * 1_000_000
                        / ripple_engine::SAMPLE_RATE as i64;
                let session = core.beats_at(t);
                if let Some(song) = locator.step(t, app.map(|a| a.0), session, nudged, settle, own)
                {
                    core.set_arrangement(song, t);
                }
            }
            if let Ok(mut s) = shared.lock() {
                s.phase = phase(core.beats_at(t), lock.quantum);
                s.off_ms = app.map_or(0.0, |(b, bpm)| {
                    phase_offset(core.beats_at(t), b, lock.quantum) * 60_000.0 / bpm.max(1.0)
                });
            }
        }
        core.tick(now(), &mut out);
        for o in out.drain(..) {
            let _ = match o {
                Out::Multicast(d) => talk.send_to(&d, group),
                Out::Discovery(to, d) => talk.send_to(&d, to),
                Out::Measure(to, d) => measure.send_to(&d, to),
            };
        }
        if let Ok(mut s) = shared.lock() {
            s.nudge += nudge;
            s.bpm = core.bpm();
            s.peers = core.peers();
            for e in core.events.drain(..) {
                s.events.push(match e {
                    Event::Tempo(bpm) => json!({ "type": "link", "bpm": bpm }),
                    Event::Playing(p) => {
                        asked = Some(p);
                        json!({ "type": "link", "playing": p })
                    }
                    Event::Locate(beat) => {
                        locator.asked(now());
                        json!({ "type": "link", "locate": beat })
                    }
                });
            }
        }
    }
    let _ = talk.send_to(&core.bye(), group);
    link_audio.stop(&aud, group, audio.as_deref());
    Ok(())
}

/// Link Audio on the Link thread: its socket's datagrams in, the master's tap out to the
/// subscribers, the chosen channel into the receiving tap ([`audio`]).
struct LinkAudio {
    sender: audio::Sender,
    receiver: audio::Receiver,
    sends: Vec<audio::Send>,
    play: Vec<f32>,
    chunk: Vec<f32>,
    packet: Vec<u8>,
    was_wanted: bool,
    last_status: i64,
}

/// The most the receiving tap holds before packets are dropped (100 ms of stereo): bounds how
/// late the peer's channel plays when the two interfaces' clocks drift apart.
const AUDIO_HELD: usize = 9_600;

impl LinkAudio {
    fn new(node: Id) -> Self {
        Self {
            sender: audio::Sender::new(node, "Ripple Workspace"),
            receiver: audio::Receiver::new(node),
            sends: Vec::new(),
            play: Vec::with_capacity(audio::FRAMES * 2 * (audio::WAIT + 2)),
            chunk: vec![0.0; 8192],
            packet: vec![0u8; audio::MAX_PACKET],
            was_wanted: false,
            last_status: i64::MIN / 2,
        }
    }

    /// A datagram with Link Audio's magic.
    fn heard(&mut self, from: SocketAddr, d: &[u8], core: &Core, now: i64) {
        if let Some(m) = audio::Msg::decode(d) {
            self.sender.heard(from, &m, now);
            self.receiver
                .heard(from, m, core.ghost(now), now, &mut self.play);
        }
    }

    fn step(
        &mut self,
        sock: &UdpSocket,
        group: SocketAddr,
        core: &Core,
        taps: Option<&crate::audio::Shared>,
        shared: &Mutex<Shared>,
        now: i64,
    ) {
        while let Ok((n, from)) = sock.recv_from(&mut self.packet) {
            let d = self.packet[..n].to_vec();
            self.heard(from, &d, core, now);
        }
        let (send, name, from) = shared
            .lock()
            .map(|s| (s.audio_send, s.audio_name.clone(), s.audio_from))
            .unwrap_or((false, String::new(), None));
        if !send && self.sender.on {
            self.sender.stop(&mut self.sends);
        }
        self.sender.on = send;
        if !name.is_empty() && name != self.sender.name {
            self.sender.name = name;
        }
        self.receiver.choose(from, &mut self.sends);
        self.sender.tick(core.session, now, &mut self.sends);
        self.receiver.tick(now, &mut self.sends);
        if let Some(t) = taps {
            // Out: the master, once someone listens.
            let wanted = self.sender.wanted();
            if wanted && !self.was_wanted {
                t.link_send.clear();
            }
            self.was_wanted = wanted;
            t.link_send.on.store(wanted, Ordering::Relaxed);
            loop {
                let n = t.link_send.read(&mut self.chunk);
                if n == 0 {
                    break;
                }
                let latency = crate::audio::ns_to_frames(t.out_latency_ns.load(Ordering::Relaxed));
                let behind = t.link_send.len() / 2 + latency as usize;
                self.sender
                    .push(&self.chunk[..n], core.ghost(now), behind, &mut self.sends);
            }
            // In: the chosen channel, in order, at most AUDIO_HELD waiting.
            t.link_recv
                .on
                .store(self.receiver.from.is_some(), Ordering::Relaxed);
            if !self.play.is_empty() {
                if t.link_recv.len() + self.play.len() <= AUDIO_HELD {
                    t.link_recv.write(self.play.iter().copied());
                } else {
                    self.receiver.lost += (self.play.len() / (audio::FRAMES * 2)) as u64;
                }
                self.play.clear();
            }
        } else {
            self.play.clear();
        }
        for o in self.sends.drain(..) {
            let _ = match o {
                audio::Send::Group(d) => sock.send_to(&d, group),
                audio::Send::To(to, d) => sock.send_to(&d, to),
            };
        }
        if now - self.last_status >= 250_000 {
            self.last_status = now;
            let channels: Vec<Value> = self
                .receiver
                .channels()
                .map(|c| {
                    json!({ "id": audio::id_text(&c.node), "name": c.name,
                        "inSession": c.session == core.session })
                })
                .collect();
            let held_ms = taps.map_or(0.0, |t| t.link_recv.len() as f64 / 96.0);
            if let Ok(mut s) = shared.lock() {
                s.audio_status = json!({
                    "channels": channels,
                    "listeners": self.sender.subscribers(),
                    "lost": self.receiver.lost,
                    "lateMs": self.receiver.late as f64 / 1000.0 + held_ms,
                    "channel": taps.map(|t| crate::audio::link_audio_channel(
                        t.in_channels.load(Ordering::Relaxed) as usize)),
                });
            }
        }
    }

    fn stop(&mut self, sock: &UdpSocket, group: SocketAddr, taps: Option<&crate::audio::Shared>) {
        self.sender.stop(&mut self.sends);
        self.receiver.choose(None, &mut self.sends);
        for o in self.sends.drain(..) {
            let _ = match o {
                audio::Send::Group(d) => sock.send_to(&d, group),
                audio::Send::To(to, d) => sock.send_to(&d, to),
            };
        }
        if let Some(t) = taps {
            t.link_send.on.store(false, Ordering::Relaxed);
            t.link_recv.on.store(false, Ordering::Relaxed);
        }
    }
}

/// **Link Audio**: a channel of audio shared between the apps in the session, as Live 12.3's
/// Link Audio does. Ableton's own wire format for it ships only in their GPL Link library, so
/// this is Ripple's own (`_rlau_v1` datagrams) and, like Arrangement Sync, works between copies
/// of Ripple Workspace. Each app may send its master as a named channel; announcing it on the
/// Link group (other Link apps skip datagrams without their magic) and streaming it to the
/// peers that subscribe. Audio packets carry 128 stereo frames, a sequence number and the
/// session's ghost time of their first frame, so a receiver knows which beat it is hearing and
/// how late. A receiver plays one peer's channel as two more input channels
/// ([`crate::audio::link_audio_channel`]), which a track records or monitors as Audio From
/// "Link Audio". The state here is driven with explicit times, so the tests run two peers
/// without a network (`tests/sim_link_audio.rs` runs them over loopback sockets).
pub mod audio {
    use super::Id;
    use std::collections::{BTreeMap, HashMap};
    use std::net::SocketAddr;

    pub const MAGIC: &[u8; 8] = b"_rlau_v1";
    const ANNOUNCE: u8 = 1;
    const SUBSCRIBE: u8 = 2;
    const AUDIO: u8 = 3;
    const BYE: u8 = 4;
    /// Stereo frames a packet (1024 bytes of samples: one datagram under any Ethernet MTU).
    pub const FRAMES: usize = 128;
    /// The longest datagram.
    pub const MAX_PACKET: usize = 64 + FRAMES * 2 * 4;
    /// Microseconds: announcing, renewing a subscription, and forgetting a quiet one.
    pub const ANNOUNCE_EVERY: i64 = 1_000_000;
    pub const RENEW_EVERY: i64 = 1_000_000;
    pub const FORGET_AFTER: i64 = 3_500_000;
    /// Packets a gap is waited on before it is played as silence (about 21 ms).
    pub const WAIT: usize = 8;

    fn micros_of(frames: usize) -> i64 {
        (frames as i64 * 1_000_000) / ripple_engine::SAMPLE_RATE as i64
    }

    /// One datagram.
    #[derive(Debug, Clone, PartialEq)]
    pub enum Msg {
        /// A channel on offer: its sender's session and name.
        Announce { node: Id, session: Id, name: String },
        /// Send me your channel (to the address this came from), for a while.
        Subscribe { node: Id },
        /// Frames (stereo, interleaved) from the ghost time `ghost` on.
        Audio {
            node: Id,
            seq: u32,
            ghost: i64,
            samples: Vec<f32>,
        },
        /// The channel ends, or the subscriber stops listening.
        Bye { node: Id },
    }

    impl Msg {
        pub fn encode(&self) -> Vec<u8> {
            let mut v = Vec::with_capacity(MAX_PACKET);
            v.extend_from_slice(MAGIC);
            let (kind, node) = match self {
                Msg::Announce { node, .. } => (ANNOUNCE, node),
                Msg::Subscribe { node } => (SUBSCRIBE, node),
                Msg::Audio { node, .. } => (AUDIO, node),
                Msg::Bye { node } => (BYE, node),
            };
            v.push(kind);
            v.extend_from_slice(node);
            match self {
                Msg::Announce { session, name, .. } => {
                    v.extend_from_slice(session);
                    let name = name.as_bytes();
                    let n = name.len().min(63);
                    // Cut on a character boundary.
                    let n = (0..=n)
                        .rev()
                        .find(|&i| std::str::from_utf8(&name[..i]).is_ok())
                        .unwrap_or(0);
                    v.push(n as u8);
                    v.extend_from_slice(&name[..n]);
                }
                Msg::Audio {
                    seq,
                    ghost,
                    samples,
                    ..
                } => {
                    v.extend_from_slice(&seq.to_be_bytes());
                    v.extend_from_slice(&ghost.to_be_bytes());
                    let frames = (samples.len() / 2).min(FRAMES);
                    v.extend_from_slice(&(frames as u16).to_be_bytes());
                    for x in &samples[..frames * 2] {
                        v.extend_from_slice(&x.to_le_bytes());
                    }
                }
                Msg::Subscribe { .. } | Msg::Bye { .. } => {}
            }
            v
        }

        pub fn decode(d: &[u8]) -> Option<Msg> {
            if d.len() < 17 || &d[..8] != MAGIC {
                return None;
            }
            let node: Id = d[9..17].try_into().ok()?;
            let rest = &d[17..];
            Some(match d[8] {
                ANNOUNCE => {
                    let session: Id = rest.get(..8)?.try_into().ok()?;
                    let n = *rest.get(8)? as usize;
                    let name = std::str::from_utf8(rest.get(9..9 + n)?).ok()?.to_string();
                    Msg::Announce {
                        node,
                        session,
                        name,
                    }
                }
                SUBSCRIBE => Msg::Subscribe { node },
                AUDIO => {
                    let seq = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?);
                    let ghost = i64::from_be_bytes(rest.get(4..12)?.try_into().ok()?);
                    let frames = u16::from_be_bytes(rest.get(12..14)?.try_into().ok()?) as usize;
                    if frames > FRAMES {
                        return None;
                    }
                    let bytes = rest.get(14..14 + frames * 8)?;
                    let samples = bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f32::from_le_bytes(*b))
                        .map(|x| if x.is_finite() { x } else { 0.0 })
                        .collect();
                    Msg::Audio {
                        node,
                        seq,
                        ghost,
                        samples,
                    }
                }
                BYE => Msg::Bye { node },
                _ => return None,
            })
        }
    }

    /// Where a datagram goes: the Link group, or one peer's Link Audio socket.
    #[derive(Debug, PartialEq)]
    pub enum Send {
        Group(Vec<u8>),
        To(SocketAddr, Vec<u8>),
    }

    /// Our channel going out: announced while on, streamed to whoever subscribed.
    pub struct Sender {
        pub node: Id,
        pub name: String,
        pub on: bool,
        subscribers: HashMap<SocketAddr, i64>,
        held: Vec<f32>,
        seq: u32,
        /// The ghost time of the next frame to go out (None until the first).
        next_ghost: Option<i64>,
        last_announce: i64,
    }

    impl Sender {
        pub fn new(node: Id, name: &str) -> Self {
            Self {
                node,
                name: name.to_string(),
                on: false,
                subscribers: HashMap::new(),
                held: Vec::with_capacity(FRAMES * 4),
                seq: 0,
                next_ghost: None,
                last_announce: i64::MIN / 2,
            }
        }

        /// Whether anyone listens (the audio callback fills the tap only then).
        pub fn wanted(&self) -> bool {
            self.on && !self.subscribers.is_empty()
        }

        pub fn subscribers(&self) -> usize {
            self.subscribers.len()
        }

        /// A peer's request (or its Bye).
        pub fn heard(&mut self, from: SocketAddr, m: &Msg, now: i64) {
            match m {
                Msg::Subscribe { .. } if self.on => {
                    self.subscribers.insert(from, now + FORGET_AFTER);
                }
                Msg::Bye { .. } => {
                    self.subscribers.remove(&from);
                }
                _ => {}
            }
        }

        /// The master's frames (stereo, interleaved), the last of them `behind` frames before
        /// `ghost_now` (the output's latency, and what is still in the tap): packets to send.
        pub fn push(&mut self, xs: &[f32], ghost_now: i64, behind: usize, out: &mut Vec<Send>) {
            if !self.wanted() {
                self.held.clear();
                self.next_ghost = None;
                return;
            }
            // Where these frames were in ghost time; re-anchored if the stream drifted past
            // 5 ms (a gap, or the two clocks' difference built up).
            self.held.extend_from_slice(&xs[..xs.len() & !1]);
            let start = ghost_now - micros_of(behind + self.held.len() / 2);
            match self.next_ghost {
                Some(g) if (g - start).abs() <= 5_000 => {}
                _ => self.next_ghost = Some(start),
            }
            let mut at = 0;
            while self.held.len() - at >= FRAMES * 2 {
                let ghost = self.next_ghost.unwrap_or(start);
                let m = Msg::Audio {
                    node: self.node,
                    seq: self.seq,
                    ghost,
                    samples: self.held[at..at + FRAMES * 2].to_vec(),
                };
                let d = m.encode();
                for &to in self.subscribers.keys() {
                    out.push(Send::To(to, d.clone()));
                }
                self.seq = self.seq.wrapping_add(1);
                self.next_ghost = Some(ghost + micros_of(FRAMES));
                at += FRAMES * 2;
            }
            self.held.drain(..at);
        }

        /// Announces the channel now and then, and forgets quiet subscribers.
        pub fn tick(&mut self, session: Id, now: i64, out: &mut Vec<Send>) {
            self.subscribers.retain(|_, until| *until > now);
            if self.on && now - self.last_announce >= ANNOUNCE_EVERY {
                self.last_announce = now;
                out.push(Send::Group(
                    Msg::Announce {
                        node: self.node,
                        session,
                        name: self.name.clone(),
                    }
                    .encode(),
                ));
            }
        }

        /// Off: a Bye to the group and to each subscriber.
        pub fn stop(&mut self, out: &mut Vec<Send>) {
            if !self.on {
                return;
            }
            self.on = false;
            let bye = Msg::Bye { node: self.node }.encode();
            for &to in self.subscribers.keys() {
                out.push(Send::To(to, bye.clone()));
            }
            out.push(Send::Group(bye));
            self.subscribers.clear();
            self.held.clear();
            self.next_ghost = None;
        }
    }

    /// A channel on offer, as heard.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Channel {
        pub node: Id,
        pub name: String,
        pub session: Id,
        /// The sender's Link Audio socket.
        pub at: SocketAddr,
        until: i64,
    }

    /// The channels on offer, and the one we play: subscribed to, its packets put back in
    /// order, a lost one played as silence once later ones have waited [`WAIT`] packets.
    pub struct Receiver {
        pub node: Id,
        channels: BTreeMap<Id, Channel>,
        /// The channel we play.
        pub from: Option<Id>,
        last_renew: i64,
        waiting: BTreeMap<u32, (i64, Vec<f32>)>,
        next: Option<u32>,
        /// Packets played as silence, and how late the last one played was (µs of ghost time
        /// from its first frame to its arrival).
        pub lost: u64,
        pub late: i64,
    }

    impl Receiver {
        pub fn new(node: Id) -> Self {
            Self {
                node,
                channels: BTreeMap::new(),
                from: None,
                last_renew: i64::MIN / 2,
                waiting: BTreeMap::new(),
                next: None,
                lost: 0,
                late: 0,
            }
        }

        pub fn channels(&self) -> impl Iterator<Item = &Channel> {
            self.channels.values()
        }

        /// Play `node`'s channel (None: none); a Bye to the one before.
        pub fn choose(&mut self, node: Option<Id>, out: &mut Vec<Send>) {
            if node == self.from {
                return;
            }
            if let Some(c) = self.from.and_then(|n| self.channels.get(&n)) {
                out.push(Send::To(c.at, Msg::Bye { node: self.node }.encode()));
            }
            self.from = node;
            self.waiting.clear();
            self.next = None;
            self.last_renew = i64::MIN / 2;
        }

        /// A datagram from `from` (`audio_at` is where its sender's Link Audio socket is for
        /// an announce, which comes over the group from another socket); frames to play, in
        /// order, appended to `play`.
        pub fn heard(
            &mut self,
            from: SocketAddr,
            m: Msg,
            ghost_now: i64,
            now: i64,
            play: &mut Vec<f32>,
        ) {
            match m {
                Msg::Announce {
                    node,
                    session,
                    name,
                } if node != self.node => {
                    self.channels.insert(
                        node,
                        Channel {
                            node,
                            name,
                            session,
                            at: from,
                            until: now + FORGET_AFTER,
                        },
                    );
                }
                Msg::Bye { node } if self.channels.get(&node).is_some_and(|c| c.at == from) => {
                    self.channels.remove(&node);
                }
                Msg::Audio {
                    node,
                    seq,
                    ghost,
                    samples,
                } if Some(node) == self.from => {
                    let next = *self.next.get_or_insert(seq);
                    // Behind what was played already (late, or repeated): dropped.
                    if seq.wrapping_sub(next) >= u32::MAX / 2 {
                        return;
                    }
                    self.waiting.insert(seq, (ghost, samples));
                    self.release(ghost_now, play);
                }
                _ => {}
            }
        }

        fn release(&mut self, ghost_now: i64, play: &mut Vec<f32>) {
            while let Some(next) = self.next {
                if let Some((ghost, s)) = self.waiting.remove(&next) {
                    self.late = ghost_now - ghost;
                    play.extend_from_slice(&s);
                } else if self.waiting.len() >= WAIT {
                    self.lost += 1;
                    play.extend(std::iter::repeat_n(0.0, FRAMES * 2));
                } else {
                    return;
                }
                self.next = Some(next.wrapping_add(1));
            }
        }

        /// Renews the subscription now and then, and forgets channels gone quiet.
        pub fn tick(&mut self, now: i64, out: &mut Vec<Send>) {
            self.channels.retain(|_, c| c.until > now);
            if let Some(c) = self.from.and_then(|n| self.channels.get(&n)) {
                if now - self.last_renew >= RENEW_EVERY {
                    self.last_renew = now;
                    out.push(Send::To(c.at, Msg::Subscribe { node: self.node }.encode()));
                }
            }
        }
    }

    /// The node id as the page names it (hex).
    pub fn id_text(id: &Id) -> String {
        id.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn id_of(text: &str) -> Option<Id> {
        if text.len() != 16 {
            return None;
        }
        let mut id = [0u8; 8];
        for (i, b) in id.iter_mut().enumerate() {
            *b = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
        }
        Some(id)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn addr(p: u16) -> SocketAddr {
            SocketAddr::from(([127, 0, 0, 1], p))
        }

        #[test]
        fn messages_round_trip_and_others_are_skipped() {
            let a = [1u8; 8];
            for m in [
                Msg::Announce {
                    node: a,
                    session: [2; 8],
                    name: "Ripple — main".into(),
                },
                Msg::Subscribe { node: a },
                Msg::Bye { node: a },
                Msg::Audio {
                    node: a,
                    seq: 7,
                    ghost: -12_345,
                    samples: (0..FRAMES * 2).map(|i| i as f32 * 0.01).collect(),
                },
            ] {
                let d = m.encode();
                assert!(d.len() <= MAX_PACKET);
                assert_eq!(Msg::decode(&d), Some(m));
            }
            // A Link discovery datagram, or a cut one, is not ours.
            assert_eq!(Msg::decode(b"_asdp_v\x01\x01\x05\x00\x00abcdefgh"), None);
            let d = Msg::Audio {
                node: a,
                seq: 1,
                ghost: 0,
                samples: vec![0.5; 8],
            }
            .encode();
            assert_eq!(Msg::decode(&d[..d.len() - 1]), None);
            assert_eq!(
                id_of(&id_text(&[0xab, 1, 2, 3, 4, 5, 6, 0xff])),
                Some([0xab, 1, 2, 3, 4, 5, 6, 0xff])
            );
        }

        #[test]
        fn a_sender_streams_only_to_subscribers_with_ghost_stamps_a_packet_apart() {
            let mut s = Sender::new([1; 8], "A");
            let mut out = Vec::new();
            s.push(&[0.1; 512], 1_000_000, 0, &mut out);
            assert!(out.is_empty(), "nobody asked");
            s.on = true;
            s.tick([9; 8], 0, &mut out);
            assert!(matches!(out.pop(), Some(Send::Group(_))));
            s.heard(addr(5000), &Msg::Subscribe { node: [2; 8] }, 0);
            assert!(s.wanted());
            // 300 frames: two packets, 44 frames held for the next.
            let xs: Vec<f32> = (0..600).map(|i| i as f32).collect();
            s.push(&xs, 1_000_000, 0, &mut out);
            assert_eq!(out.len(), 2);
            let ghosts: Vec<i64> = out
                .iter()
                .map(|o| match o {
                    Send::To(to, d) => {
                        assert_eq!(*to, addr(5000));
                        match Msg::decode(d) {
                            Some(Msg::Audio { ghost, samples, .. }) => {
                                assert_eq!(samples.len(), FRAMES * 2);
                                ghost
                            }
                            m => panic!("{m:?}"),
                        }
                    }
                    o => panic!("{o:?}"),
                })
                .collect();
            assert_eq!(ghosts[0], 1_000_000 - 6_250);
            assert_eq!(ghosts[1] - ghosts[0], 2_666);
            // The subscription lapses unless renewed.
            s.tick([9; 8], FORGET_AFTER + 1, &mut out);
            assert!(!s.wanted());
        }

        #[test]
        fn a_receiver_puts_packets_in_order_and_plays_a_lost_one_as_silence() {
            let mut r = Receiver::new([2; 8]);
            let a = [1u8; 8];
            let mut play = Vec::new();
            r.heard(
                addr(6000),
                Msg::Announce {
                    node: a,
                    session: [9; 8],
                    name: "A".into(),
                },
                0,
                0,
                &mut play,
            );
            assert_eq!(r.channels().count(), 1);
            let mut out = Vec::new();
            r.choose(Some(a), &mut out);
            r.tick(0, &mut out);
            assert_eq!(
                out,
                vec![Send::To(
                    addr(6000),
                    Msg::Subscribe { node: [2; 8] }.encode()
                )]
            );
            let packet = |seq: u32| Msg::Audio {
                node: a,
                seq,
                ghost: seq as i64 * 2_666,
                samples: vec![seq as f32 + 1.0; FRAMES * 2],
            };
            // 0, then 2 before 1, then 4..: 3 never comes.
            for seq in [0, 2, 1, 4, 5, 6, 7, 8, 9, 10, 11] {
                r.heard(addr(6000), packet(seq), 40_000, 0, &mut play);
            }
            let firsts: Vec<f32> = play.chunks(FRAMES * 2).map(|c| c[0]).collect();
            assert_eq!(
                firsts,
                vec![1.0, 2.0, 3.0, 0.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0]
            );
            assert_eq!(r.lost, 1);
            assert_eq!(r.late, 40_000 - 11 * 2_666);
            // A late 3 is dropped; another peer's audio is not played.
            r.heard(addr(6000), packet(3), 0, 0, &mut play);
            let mut other = packet(12);
            if let Msg::Audio { node, .. } = &mut other {
                *node = [7; 8];
            }
            r.heard(addr(6001), other, 0, 0, &mut play);
            assert_eq!(play.len(), 12 * FRAMES * 2);
            // A Bye from the channel's sender forgets it; quiet channels are forgotten too.
            r.heard(addr(6000), Msg::Bye { node: a }, 0, 0, &mut play);
            assert_eq!(r.channels().count(), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::new(10, 0, 0, 1), port))
    }

    #[test]
    fn tempo_is_micros_per_beat() {
        assert_eq!(micros_per_beat(120.0), 500_000);
        assert_eq!(micros_per_beat(5000.0), 60_060);
        assert!((bpm_of(micros_per_beat(999.0)) - 999.0).abs() < 1e-9);
        assert_eq!(bpm_of(10_000_000), 20.0);
    }

    #[test]
    fn timeline_maps_beats_and_ghost_time() {
        let t = Timeline::new(120.0);
        assert_eq!(t.beats(1_000_000), 2_000_000);
        assert_eq!(t.ghost(3_000_000), 1_500_000);
        // A tempo change keeps the beat where it is and raises the beat origin.
        let u = t.with_tempo(60.0, 1_000_000);
        assert_eq!(u.beats(1_000_000), 2_000_000);
        assert_eq!(u.beats(2_000_000), 3_000_000);
        assert!(u.beat_origin > t.beat_origin);
        // Before the origin, it still grows by at least one µbeat.
        let v = u.with_tempo(90.0, 0);
        assert_eq!(v.beat_origin, u.beat_origin + 1);
    }

    #[test]
    fn discovery_round_trips() {
        let s = PeerState {
            timeline: Timeline {
                tempo: 500_000,
                beat_origin: 7,
                time_origin: -3,
            },
            session: *b"sessionX",
            start_stop: StartStop {
                playing: true,
                beats: 4_000_000,
                timestamp: 99,
            },
            endpoint: Some(SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 5), 50123)),
            arrangement: None,
        };
        let d = discovery(ALIVE, *b"nodenode", Some(&s));
        // 20 header + tmln 32 + sess 16 + stst 25 + mep4 14, as the spec measures.
        assert_eq!(d.len(), 107);
        assert_eq!(&d[0..12], b"_asdp_v\x01\x01\x05\x00\x00");
        assert_eq!(read_discovery(&d), Some((ALIVE, 5, *b"nodenode", Some(s))));
        let bye = discovery(BYEBYE, *b"nodenode", None);
        assert_eq!(bye.len(), 20);
        assert_eq!(read_discovery(&bye), Some((BYEBYE, 0, *b"nodenode", None)));
        // Unknown entries are skipped; one running past the end spoils the message.
        let mut x = d.clone();
        entry(&mut x, u32::from_be_bytes(*b"zzzz"), |o| {
            o.extend_from_slice(&[1, 2, 3])
        });
        assert!(read_discovery(&x).is_some());
        assert!(read_discovery(&d[..d.len() - 1]).is_none());
        assert!(read_discovery(b"_asdp_v\x01\x01\x05\x00\x01nodenode").is_none());
    }

    #[test]
    fn ping_and_pong_shapes() {
        let p1 = ping(1000, None);
        assert_eq!(p1.len(), 25);
        let p2 = ping(2000, Some(1500));
        assert_eq!(p2.len(), 41);
        let q = pong(&p2, *b"sessionX", 777).unwrap();
        assert_eq!(q.len(), 73);
        assert_eq!(read_pong(&q), Some((*b"sessionX", 777, 2000, 1500)));
        assert_eq!(pong(&p1, *b"sessionX", 1).unwrap().len(), 57);
        // Pings with more than 32 bytes of payload go unanswered.
        let mut big = p2.clone();
        entry(&mut big, 1, |o| o.push(0));
        assert!(pong(&big, *b"sessionX", 1).is_none());
    }

    #[test]
    fn offsets_and_join_rule() {
        let mut v = Vec::new();
        // Ghost runs 10 s ahead; a 2 ms round trip, symmetric.
        samples(2000, 1000 + 10_000_000, 1, 0, &mut v);
        samples(4000, 3000 + 10_000_000, 2000, 1000 + 10_000_000, &mut v);
        assert_eq!(v.len(), 3);
        assert!(v.iter().all(|s| (s - 10_000_000.0).abs() <= 1.0), "{v:?}");
        assert_eq!(median(&mut [5.0, 1.0, 100.0]), 5.0);
        assert!(should_join(2_000_000, 1_000_000, [9; 8], [1; 8]));
        assert!(!should_join(1_000_000, 2_000_000, [1; 8], [9; 8]));
        assert!(should_join(1_000_000, 1_100_000, [1; 8], [9; 8]));
        assert!(!should_join(1_100_000, 1_000_000, [9; 8], [1; 8]));
    }

    /// Two peers on a pretend network, each with its own clock (b's is 7 s behind a's).
    fn run_two(a: &mut Core, b: &mut Core, from: i64, to: i64) {
        let (ea, eb) = (addr(1), addr(2));
        let skew = 7_000_000;
        let mut t = from;
        let mut to_a: Vec<(SocketAddr, Out)> = Vec::new();
        let mut to_b: Vec<(SocketAddr, Out)> = Vec::new();
        while t < to {
            let mut out = Vec::new();
            for (f, o) in to_a.drain(..) {
                match o {
                    Out::Measure(_, d) => a.measurement(f, &d, t, &mut out),
                    Out::Multicast(d) | Out::Discovery(_, d) => a.discovery(f, &d, t, &mut out),
                }
            }
            a.tick(t, &mut out);
            to_b.extend(out.drain(..).map(|o| (ea, o)));
            for (f, o) in std::mem::take(&mut to_b) {
                match o {
                    Out::Measure(_, d) => b.measurement(f, &d, t - skew, &mut out),
                    Out::Multicast(d) | Out::Discovery(_, d) => {
                        b.discovery(f, &d, t - skew, &mut out)
                    }
                }
            }
            b.tick(t - skew, &mut out);
            to_a.extend(out.drain(..).map(|o| (eb, o)));
            t += 500; // half a millisecond each way
        }
    }

    #[test]
    fn newcomer_joins_the_older_session_and_shares_tempo_and_transport() {
        let ep = |p| match addr(p) {
            SocketAddr::V4(a) => Some(a),
            _ => None,
        };
        let mut a = Core::new([1; 8], 120.0, 10_000_000, ep(1));
        a.set_playing(true, 20_000_000);
        let t0 = 20_000_000;
        // b starts 5 s later at another tempo, on a clock 7 s behind.
        let mut b = Core::new([0; 8], 90.0, t0 - 7_000_000, ep(2));
        run_two(&mut a, &mut b, t0, t0 + 2_000_000);
        assert_eq!(
            b.session, a.session,
            "the newcomer joined the older session"
        );
        assert_eq!(a.session, [1; 8]);
        assert_eq!(b.bpm(), 120.0);
        assert!(b.events.contains(&Event::Tempo(120.0)));
        assert!(b.events.contains(&Event::Playing(true)));
        assert_eq!((a.peers(), b.peers()), (1, 1));
        // Same ghost time on both (within the pretend network's half-millisecond steps).
        let t = t0 + 2_000_000;
        assert!((a.ghost(t) - b.ghost(t - 7_000_000)).abs() <= 1000);

        // b changes the tempo and stops; a follows.
        b.events.clear();
        b.set_tempo(100.0, t - 7_000_000);
        b.set_playing(false, t - 7_000_000);
        run_two(&mut a, &mut b, t, t + 1_000_000);
        assert_eq!(a.bpm(), 100.0);
        assert!(a.events.contains(&Event::Tempo(100.0)));
        assert!(a.events.contains(&Event::Playing(false)));
        assert!(!a.start_stop.playing);

        // a leaves: b founds a fresh session, keeping the tempo.
        let mut out = Vec::new();
        b.discovery(addr(1), &a.bye(), t + 1_000_000 - 7_000_000, &mut out);
        assert_eq!(b.peers(), 0);
        assert_eq!(b.session, b.node);
        assert_ne!(b.session, [1; 8]);
        assert_eq!(b.bpm(), 100.0);
    }

    #[test]
    fn the_arrangement_entry_round_trips_and_others_skip_it() {
        let a = Arrangement {
            song: 16_000_000,
            beats: 1_234_567_890,
            timestamp: 42,
        };
        let s = PeerState {
            timeline: Timeline::new(120.0),
            session: *b"sessionX",
            start_stop: StartStop::default(),
            endpoint: None,
            arrangement: Some(a),
        };
        let d = discovery(ALIVE, *b"nodenode", Some(&s));
        let (_, _, _, got) = read_discovery(&d).unwrap();
        assert_eq!(got.unwrap().arrangement, Some(a));
        assert_eq!(a.song_at(1_234_567_890 + 2_000_000), 18_000_000);
        // Without it the datagram is as the spec measures; an app that doesn't know `rasy`
        // reads the rest (unknown entries are skipped).
        let plain = discovery(
            ALIVE,
            *b"nodenode",
            Some(&PeerState {
                arrangement: None,
                ..s
            }),
        );
        assert_eq!(d.len(), plain.len() + 8 + 24);
        let mut unknown = d.clone();
        let at = unknown.len() - 32;
        unknown[at..at + 4].copy_from_slice(b"zzzz");
        let (_, _, _, got) = read_discovery(&unknown).unwrap();
        assert_eq!(got.unwrap().arrangement, None);
    }

    #[test]
    fn a_peer_at_bar_five_positions_the_other_there() {
        let ep = |p| match addr(p) {
            SocketAddr::V4(a) => Some(a),
            _ => None,
        };
        let skew = 7_000_000;
        let t0 = 20_000_000;
        let mut a = Core::new([1; 8], 120.0, 10_000_000, ep(1));
        let mut b = Core::new([0; 8], 120.0, t0 - skew, ep(2));
        a.arrange = true;
        b.arrange = true;
        run_two(&mut a, &mut b, t0, t0 + 2_000_000);
        assert_eq!(b.session, a.session);
        b.events.clear();
        // a starts from bar 5 (beat 16 of 4/4) at t; b is told to locate there, and to start.
        let t = t0 + 2_000_000;
        a.set_arrangement(16.0, t);
        a.set_playing(true, t);
        run_two(&mut a, &mut b, t, t + 1_000_000);
        let i = b.events.iter().position(|e| matches!(e, Event::Locate(_)));
        let j = b.events.iter().position(|e| *e == Event::Playing(true));
        let (Some(i), Some(j)) = (i, j) else {
            panic!("b locates and starts: {:?}", b.events)
        };
        assert!(i < j, "it finds its place before it starts");
        let Event::Locate(at) = b.events[i] else {
            unreachable!()
        };
        // Heard within the pretend network's first round: still bar 5, a few ms in.
        assert!((16.0..16.1).contains(&at), "bar 5: beat {at}");
        // Where a's arrangement is, b's is too, at any moment after.
        let now = t + 3_000_000;
        let (sa, sb) = (a.arrangement.unwrap(), b.arrangement.unwrap());
        let a_song = sa.song_at(a.timeline.beats(a.ghost(now)));
        let b_song = sb.song_at(b.timeline.beats(b.ghost(now - skew)));
        assert!((a_song - b_song).abs() < 2_000, "{a_song} {b_song} µbeats");
        assert!(
            (a_song as f64 / 1e6 - 22.0).abs() < 0.01,
            "3 s at 120 after bar 5"
        );
        // The same place told again moves nothing; a jump to bar 9 does.
        b.events.clear();
        let t2 = t + 3_000_000;
        a.set_arrangement(a_song as f64 / 1e6, t2);
        run_two(&mut a, &mut b, t2, t2 + 500_000);
        assert!(
            !b.events.iter().any(|e| matches!(e, Event::Locate(_))),
            "{:?}",
            b.events
        );
        a.set_arrangement(32.0, t2 + 500_000);
        run_two(&mut a, &mut b, t2 + 500_000, t2 + 1_000_000);
        assert!(b
            .events
            .iter()
            .any(|e| matches!(e, Event::Locate(x) if (32.0..32.1).contains(x))));
        // With Arrangement Sync off, b neither follows nor tells.
        b.arrange = false;
        b.events.clear();
        a.set_arrangement(48.0, t2 + 1_000_000);
        run_two(&mut a, &mut b, t2 + 1_000_000, t2 + 1_500_000);
        assert!(!b.events.iter().any(|e| matches!(e, Event::Locate(_))));
        assert_eq!(b.state().arrangement, None);
    }

    #[test]
    fn the_locator_hears_starts_and_jumps_but_not_nudges_or_asked_locates() {
        let mut l = Locator::default();
        let ms = 1_000;
        // Stopped: nothing.
        assert_eq!(l.step(0, None, 10.0, 0.0, 0, true), None);
        // Its own start at beat 0 (session at 10.3), nudged 1.7 beats into the bar at once:
        // told once the nudge has landed, with where it then is.
        assert_eq!(l.step(5 * ms, Some(0.0), 10.3, 1.7, 60 * ms, true), None);
        assert_eq!(
            l.step(10 * ms, Some(0.01), 10.31, 0.0, 0, true),
            None,
            "landing"
        );
        assert_eq!(l.step(70 * ms, Some(1.84), 10.44, 0.0, 0, true), Some(1.84));
        // Playing on, small nudges: nothing.
        assert_eq!(l.step(75 * ms, Some(1.85), 10.45, 0.0, 0, true), None);
        assert_eq!(
            l.step(80 * ms, Some(1.86), 10.46, 0.002, 10 * ms, true),
            None
        );
        assert_eq!(l.step(100 * ms, Some(1.902), 10.5, 0.0, 0, true), None);
        // A jump to bar 9 (beat 32): told.
        assert_eq!(
            l.step(105 * ms, Some(32.0), 10.51, 0.0, 0, true),
            Some(32.0)
        );
        assert_eq!(l.step(110 * ms, Some(32.01), 10.52, 0.0, 0, true), None);
        // A locate the session asked for: not told back.
        l.asked(115 * ms);
        assert_eq!(l.step(120 * ms, Some(64.0), 10.53, 0.0, 0, true), None);
        assert_eq!(l.step(600 * ms, Some(64.9), 11.5, 0.0, 0, true), None);
        // Stopped, then started by the session: not told either.
        assert_eq!(l.step(700 * ms, None, 11.7, 0.0, 0, true), None);
        assert_eq!(l.step(705 * ms, Some(4.0), 11.71, 0.0, 0, false), None);
        assert_eq!(l.step(800 * ms, Some(4.2), 11.91, 0.0, 0, false), None);
    }

    #[test]
    fn phase_offsets_take_the_nearer_way() {
        assert_eq!(phase(9.5, 4.0), 1.5);
        assert_eq!(phase(-0.5, 4.0), 3.5);
        assert_eq!(phase_offset(5.0, 4.5, 4.0), 0.5);
        assert_eq!(phase_offset(4.0, 7.5, 4.0), 0.5, "a bar apart is in phase");
        assert_eq!(phase_offset(4.5, 5.0, 4.0), -0.5);
        assert_eq!(phase_offset(1.0, 0.0, 1.0), 0.0);
        assert_eq!(quantum_of(8.0), 8.0);
        assert_eq!(quantum_of(3.0), 4.0);
    }

    #[test]
    fn two_cores_agree_on_phase_and_their_transports_line_up() {
        let ep = |p| match addr(p) {
            SocketAddr::V4(a) => Some(a),
            _ => None,
        };
        let skew = 7_000_000;
        let fpb = 24_000.0; // 120 bpm
                            // App a plays from beat 0 at 10.3 s, alone: the session takes its phase.
        let mut a = Core::new([1; 8], 120.0, 10_000_000, ep(1));
        let mut lock_a = PhaseLock::default();
        let a_beat = |t: i64| (t - 10_300_000) as f64 / 500_000.0;
        let t0 = 12_000_000;
        assert_eq!(lock_a.step(&mut a, t0, Some((a_beat(t0), 120.0))), 0);
        assert!(phase_offset(a.beats_at(t0), a_beat(t0), 4.0).abs() < 1e-6);
        // b (its clock 7 s behind) joins.
        let mut b = Core::new([0; 8], 120.0, t0 - skew, ep(2));
        run_two(&mut a, &mut b, t0, t0 + 2_000_000);
        assert_eq!(b.session, a.session);
        let t = t0 + 2_000_000;
        for q in [1.0, 2.0, 4.0, 8.0] {
            let d = phase_offset(a.beats_at(t), b.beats_at(t - skew), q);
            assert!(d.abs() * 500.0 < 1.0, "quantum {q}: {} ms apart", d * 500.0);
        }
        // b's transport starts at its beat 0 now, out of phase; its lock moves it in phase at
        // once and keeps it there (each nudge lands as the engine applies it).
        let mut lock_b = PhaseLock::default();
        let start = t;
        let mut moved = 0.0;
        let b_beat = |t: i64, moved: f64| (t - start) as f64 / 500_000.0 + moved;
        let mut nudges = 0;
        for k in 0..400 {
            let now = start + k * 5_000;
            let n = lock_b.step(&mut b, now - skew, Some((b_beat(now, moved), 120.0)));
            if n != 0 {
                nudges += 1;
                moved += n as f64 / fpb;
            }
            if k == 0 {
                assert!(n > 0, "on start it jumps forward into the bar");
            }
        }
        let now = start + 400 * 5_000;
        let off_ms = phase_offset(a_beat(now), b_beat(now, moved), 4.0) * 500.0;
        assert!(off_ms.abs() < 1.0, "the two transports {off_ms} ms apart");
        assert_eq!(nudges, 1, "in phase after the start: nothing more to do");
    }

    #[test]
    fn peers_time_out_and_alive_is_paced() {
        let mut a = Core::new([1; 8], 120.0, 0, None);
        let mut out = Vec::new();
        a.tick(0, &mut out);
        a.tick(100_000, &mut out);
        assert_eq!(out.len(), 1, "one Alive per 250 ms");
        a.tick(250_000, &mut out);
        assert_eq!(out.len(), 2);
        a.set_tempo(130.0, 260_000);
        a.tick(280_000, &mut out);
        assert_eq!(out.len(), 2, "a change waits 50 ms after the last Alive");
        a.tick(300_000, &mut out);
        assert_eq!(out.len(), 3);
        // A peer in our session that goes quiet is dropped after its ttl and a second.
        let s = PeerState {
            timeline: a.timeline,
            session: a.session,
            start_stop: StartStop::default(),
            endpoint: None,
            arrangement: None,
        };
        out.clear();
        a.discovery(
            addr(9),
            &discovery(ALIVE, [2; 8], Some(&s)),
            1_000_000,
            &mut out,
        );
        assert!(
            matches!(out[0], Out::Discovery(_, _)),
            "an Alive is answered"
        );
        assert_eq!(a.peers(), 1);
        a.tick(6_900_000, &mut out);
        assert_eq!(a.peers(), 1);
        a.tick(7_100_000, &mut out);
        assert_eq!(a.peers(), 0);
    }

    /// Two Links on this computer find each other over real multicast (needs a network that
    /// carries it, so it runs only when asked: `cargo test -p ripple-native link -- --ignored`).
    #[test]
    #[ignore]
    fn two_links_on_this_computer() {
        let engine = |bpm: f64| {
            let (e, c) = ripple_engine::new(ripple_engine::Config::default());
            let mut l = Link::new(c.status().clone(), None);
            l.set_tempo(bpm);
            (l, (e, c))
        };
        let (mut a, _ea) = engine(120.0);
        let (mut b, _eb) = engine(95.0);
        a.set_enabled(true);
        // Over the protocol's half-second tie, so a's session is the older for sure.
        std::thread::sleep(Duration::from_millis(1000));
        b.set_enabled(true);
        let mut joined = false;
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(100));
            if a.status()["peers"] == 1 && b.status()["peers"] == 1 {
                joined = true;
                break;
            }
        }
        assert!(joined, "{} {}", a.status(), b.status());
        assert_eq!(b.status()["bpm"], 120.0);
        assert!(b.take_events().iter().any(|e| e["bpm"] == 120.0));
        // Follow Only on b: its tempo stays home, a's still reaches it.
        b.set_follow_only(true);
        b.set_tempo(150.0);
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(a.status()["bpm"], 120.0, "{}", a.status());
        assert_eq!(b.status()["followOnly"], true);
        a.set_tempo(111.0);
        let mut heard = false;
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(100));
            if b.take_events()
                .iter()
                .any(|e| (e["bpm"].as_f64().unwrap_or(0.0) - 111.0).abs() < 0.01)
            {
                heard = true;
                break;
            }
        }
        assert!(heard, "{}", b.status());
    }
}

#[cfg(test)]
#[path = "link_testplan.rs"]
mod testplan;
