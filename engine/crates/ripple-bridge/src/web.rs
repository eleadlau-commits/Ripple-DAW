//! The bridge in the browser: today's AudioWorklet engine (`app/web/engine-worklet.js` on
//! `ripple_wasm.wasm`), driven with the very messages the page's EngineLink posts
//! (`app/web/lite/engine.js`). The worklet is reached through a [`Port`]: on wasm32,
//! [`crate::worklet::WorkletPort`] (the AudioWorkletNode's message port); in tests, anything
//! that answers as the worklet does.
//!
//! As in engine.js: messages go together as one `batch` (sent at [`EngineBridge::poll`] or when
//! a sync ends), samples go with their buffers and come back with the worklet's id (messages
//! that name a sample wait for it, in order), statuses come back as a Float64Array that is
//! handed back, and one sent before the engine saw the last seek is skipped.

use crate::media::Audio;
use crate::msg::EngineMsg;
use crate::status;
use crate::sync::{Sink, SongChange, SongSync};
use crate::{
    live_message, AudioRequest, AudioSetup, EngineBridge, LiveTarget, Meters, PluginWindow,
    RenderRequest, Rendered, SampleId, Song, Take, TrackInput, Transport, WindowParent, RATE,
};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

/// What goes to the worklet.
#[derive(Clone, Debug, PartialEq)]
pub enum Outgoing {
    /// Plain messages, in order (posted as one `{ type: 'batch', json }` when more than one).
    Batch(Vec<Value>),
    /// `{ type: 'sample', ref, left, right, now }`, the buffers transferred.
    Sample {
        reference: u32,
        left: Vec<f32>,
        right: Vec<f32>,
    },
    /// `{ type: 'status-back', s }`: a status read, for the worklet to fill again.
    StatusBack(Vec<f64>),
}

/// What comes back from the worklet.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    /// `{ type: 'status', s }`.
    Status(Vec<f64>),
    /// `{ type: 'sample', ref, id }`: a sample is in the engine.
    Sample { reference: u32, id: u32 },
    /// `{ type: 'takes', ref, takes: [{ track, start, left, right }] }`.
    Takes(Vec<Take>),
    /// Anything else (Pd, probes, scope...), as it came.
    Other(Value),
}

/// The worklet's message port as the WebBridge uses it.
pub trait Port {
    fn post(&mut self, m: Outgoing);
    /// What arrived since the last call.
    fn receive(&mut self) -> Vec<Incoming>;
    /// The audio clock, seconds (the playhead is smoothed with it).
    fn now(&self) -> f64;
}

/// The worklet's side as the sync sees it.
struct Link<P: Port> {
    port: P,
    tracks: usize,
    outbox: Vec<Value>,
    /// Messages waiting for a sample's engine id, in order (and everything after them).
    held: VecDeque<EngineMsg>,
    ids: HashMap<SampleId, u32>,
    refs: HashMap<u32, SampleId>,
    next_sample: SampleId,
}

impl<P: Port> Link<P> {
    fn ready(&self, m: &EngineMsg) -> bool {
        m.samples().iter().all(|s| self.ids.contains_key(s))
    }
    fn post_now(&mut self, m: EngineMsg) {
        let v = m.with_samples(&|s| self.ids[&s]);
        self.outbox.push(v);
    }
    fn flush(&mut self) {
        if !self.outbox.is_empty() {
            let list = std::mem::take(&mut self.outbox);
            self.port.post(Outgoing::Batch(list));
        }
    }
    fn release(&mut self) {
        while let Some(m) = self.held.front() {
            if !self.ready(m) {
                break;
            }
            let m = self.held.pop_front().unwrap();
            self.post_now(m);
        }
    }
}

impl<P: Port> Sink for Link<P> {
    fn send(&mut self, m: EngineMsg) {
        if self.held.is_empty() && self.ready(&m) {
            self.post_now(m);
        } else {
            self.held.push_back(m);
        }
    }
    fn add_sample(&mut self, audio: Audio) -> SampleId {
        self.next_sample += 1;
        let id = self.next_sample;
        // Ahead of the messages that name it (order kept: what came before goes first).
        self.flush();
        self.refs.insert(id, id);
        self.port.post(Outgoing::Sample {
            reference: id,
            left: audio.left,
            right: audio.right,
        });
        id
    }
    fn relane(&mut self, to: &[u32]) -> bool {
        if to.len() > self.tracks {
            return false;
        }
        self.send(EngineMsg::Relane { to: to.to_vec() });
        true
    }
    fn native(&self) -> bool {
        false
    }
}

/// The bridge to the browser's AudioWorklet engine.
pub struct WebBridge<P: Port> {
    link: Link<P>,
    sync: SongSync,
    seq: u64,
    transport: Transport,
    /// The audio clock when the position was last known.
    at: f64,
    loop_range: Option<(u64, u64)>,
    meters: Meters,
    takes: Vec<Take>,
    asked_takes: bool,
    next_ref: u32,
    /// Each track's and return's session as the last status said.
    session: Vec<crate::SlotState>,
    returns_session: Vec<crate::SlotState>,
}

impl<P: Port> WebBridge<P> {
    /// A bridge on a worklet made with `tracks` tracks (engine.js: 64 by default).
    pub fn new(port: P, tracks: usize) -> Self {
        WebBridge {
            link: Link {
                port,
                tracks,
                outbox: Vec::new(),
                held: VecDeque::new(),
                ids: HashMap::new(),
                refs: HashMap::new(),
                next_sample: 0,
            },
            sync: SongSync::new(),
            seq: 0,
            transport: Transport::default(),
            at: 0.0,
            loop_range: None,
            meters: Meters::default(),
            takes: Vec::new(),
            asked_takes: false,
            next_ref: 1_000_000,
            session: Vec::new(),
            returns_session: Vec::new(),
        }
    }

    /// The port (tests read what was posted).
    pub fn port(&mut self) -> &mut P {
        &mut self.link.port
    }

    /// Everything waiting goes to the worklet now.
    pub fn flush(&mut self) {
        self.link.flush();
    }

    /// The sync's memory (tests).
    pub fn sync_state(&self) -> &SongSync {
        &self.sync
    }

    fn send(&mut self, m: EngineMsg) {
        self.link.send(m);
    }

    /// The messages that make an engine play `song` from a fresh start, for an offline engine
    /// (the page's export worker takes the same list): samples it names are this engine's.
    pub fn song_messages(&mut self, song: &Song) -> Vec<Value> {
        struct Rec<'a, P: Port>(&'a mut Link<P>, Vec<Value>);
        impl<P: Port> Sink for Rec<'_, P> {
            fn send(&mut self, m: EngineMsg) {
                let v = m.with_samples(&|s| self.0.ids.get(&s).copied().unwrap_or(0));
                self.1.push(v);
            }
            fn add_sample(&mut self, audio: Audio) -> SampleId {
                self.0.add_sample(audio)
            }
            fn relane(&mut self, _: &[u32]) -> bool {
                false
            }
            fn native(&self) -> bool {
                false
            }
        }
        let mut fresh = SongSync::new();
        fresh.share_media(&self.sync);
        let mut rec = Rec(&mut self.link, Vec::new());
        fresh.open(song, &mut rec);
        rec.1
    }
}

impl<P: Port> EngineBridge for WebBridge<P> {
    fn open_song(&mut self, song: &Song) {
        self.sync.open(song, &mut self.link);
        self.link.flush();
    }
    fn song_changed(&mut self, song: &Song, change: &SongChange) {
        self.sync.sync(song, change, &mut self.link);
        self.link.flush();
    }
    fn add_media(&mut self, id: &str, audio: Audio) {
        self.sync.add_media(&mut self.link, id, audio);
    }
    fn skipped(&self) -> Vec<String> {
        self.sync.skipped.clone()
    }

    fn play(&mut self) {
        self.transport.position = self.transport().position;
        self.at = self.link.port.now();
        self.transport.playing = true;
        self.send(EngineMsg::Play);
        self.link.flush();
    }
    fn stop(&mut self) {
        self.transport.position = self.transport().position;
        self.transport.playing = false;
        self.send(EngineMsg::Stop);
        self.link.flush();
    }
    fn locate(&mut self, frame: u64) {
        self.transport.position = frame as f64;
        self.at = self.link.port.now();
        self.seq += 1;
        self.send(EngineMsg::Seek {
            frame,
            seq: self.seq,
        });
        self.link.flush();
    }
    fn preview_loop(&mut self, range: Option<(u64, u64)>) {
        let (start, end) = range.unwrap_or((0, 0));
        self.loop_range = range.filter(|r| r.1 > r.0);
        self.send(EngineMsg::Loop { start, end });
        self.sync.forget_transport();
        self.link.flush();
    }
    fn preview_tempo(&mut self, bpm: f64) {
        let m = self.sync.preview_timing(bpm);
        self.send(m);
        self.sync.forget_transport();
        self.link.flush();
    }
    fn end_preview(&mut self, song: &Song) {
        self.sync.forget_transport();
        self.sync.sync_all(song, &mut self.link);
        self.link.flush();
    }
    fn set_metronome(&mut self, on: bool) {
        self.send(EngineMsg::Metronome { on });
    }
    fn set_count_in(&mut self, frames: u64) {
        self.send(EngineMsg::CountIn { frames });
    }

    fn transport(&self) -> Transport {
        let mut t = self.transport;
        if t.playing && !t.counting {
            let p = t.position + (self.link.port.now() - self.at).max(0.0) * RATE;
            t.position = match self.loop_range {
                Some((a, b)) if t.position < b as f64 && p >= b as f64 => {
                    a as f64 + (p - a as f64) % (b - a) as f64
                }
                _ => p,
            };
        }
        t
    }
    fn meters(&mut self) -> Meters {
        std::mem::take(&mut self.meters)
    }

    fn live(&mut self, target: &LiveTarget, value: f64) -> bool {
        let m = match target {
            LiveTarget::Send { lane, send } => self.sync.live_send(*lane, *send, value as f32),
            LiveTarget::Device {
                lane,
                device,
                field,
            } => self.sync.live_device(*lane, device, field, value),
            LiveTarget::Plugin { .. } => None,
            t => live_message(t, value),
        };
        let Some(m) = m else { return false };
        self.sync.forget_live(target);
        self.send(m);
        self.link.flush();
        true
    }
    fn override_automation(&mut self, song: &Song, lane: usize, key: Option<&str>, on: bool) {
        let changed = match key {
            Some(k) => self.sync.set_overridden(lane, k, on),
            None => self.sync.clear_overridden(),
        };
        if changed {
            self.sync.sync_all(song, &mut self.link);
            self.link.flush();
        }
    }
    fn end_live(&mut self, song: &Song, target: &LiveTarget) {
        self.sync.forget_live(target);
        self.sync.sync_all(song, &mut self.link);
        self.link.flush();
    }
    fn launch_slot(&mut self, lane: usize, scene: usize, at: u64) {
        self.send(SongSync::launch_slot(lane, scene, at, None));
        self.link.flush();
    }
    fn stop_slot(&mut self, lane: usize, at: u64) {
        self.send(SongSync::stop_slot(lane, at));
        self.link.flush();
    }
    fn back_to_arrangement(&mut self) {
        self.send(SongSync::back_to_arrangement());
        self.link.flush();
    }
    fn launch_slot_from(&mut self, lane: usize, scene: usize, at: u64, origin: Option<u64>) {
        self.send(SongSync::launch_slot(lane, scene, at, origin));
        self.link.flush();
    }
    fn repeat_slot(&mut self, lane: usize, scene: Option<usize>, quant: [f64; 2]) {
        self.send(SongSync::repeat_slot(lane, scene, quant));
        self.link.flush();
    }
    fn launch_slot_as(
        &mut self,
        song: &Song,
        lane: usize,
        scene: usize,
        at: u64,
        origin: Option<u64>,
        gain: f64,
        take: Option<&str>,
    ) {
        self.sync
            .launch_slot_as(song, &mut self.link, lane, scene, at, origin, gain, take);
        self.link.flush();
    }
    fn slot_state(&self, lane: usize) -> Option<crate::SlotState> {
        let r = crate::sync::RETURN_LANE;
        if lane >= r {
            return self.returns_session.get(lane - r).copied();
        }
        self.session
            .get(lane)
            .copied()
            .or(Some(crate::SlotState::default()))
    }
    fn note(&mut self, lane: usize, pitch: u8, velocity: f32, audition: bool) {
        self.send(if audition {
            EngineMsg::Audition {
                track: lane,
                pitch,
                velocity,
            }
        } else {
            EngineMsg::Note {
                track: lane,
                pitch,
                velocity,
            }
        });
        self.link.flush();
    }

    fn audio_devices(&self) -> Vec<String> {
        Vec::new()
    }
    fn audio_setup(&self) -> Option<AudioSetup> {
        None
    }
    fn set_audio(&mut self, _: &AudioRequest) -> Result<Option<String>, String> {
        Err("the browser chooses its own audio output".into())
    }

    fn arm(&mut self, lane: usize, input: Option<TrackInput>) {
        self.send(EngineMsg::Input {
            track: lane,
            channel: input.map(|i| i.channel as i32),
            stereo: input.is_some_and(|i| i.stereo),
        });
        self.send(EngineMsg::Arm {
            track: lane,
            on: input.is_some(),
        });
        self.link.flush();
    }
    fn arm_notes(&mut self, lane: usize, on: bool) {
        self.send(EngineMsg::Arm { track: lane, on });
        self.link.flush();
    }
    fn record(&mut self, on: bool) {
        self.transport.recording = on;
        self.send(EngineMsg::Record { on });
        self.link.flush();
    }
    fn take_recordings(&mut self) -> Vec<Take> {
        if !self.asked_takes {
            self.next_ref += 1;
            self.asked_takes = true;
            self.link
                .outbox
                .push(json!({ "type": "takes", "ref": self.next_ref }));
            self.link.flush();
        }
        std::mem::take(&mut self.takes)
    }

    unsafe fn open_plugin_window(
        &mut self,
        _: usize,
        _: i32,
        _: WindowParent,
    ) -> Result<PluginWindow, String> {
        Err("VST3 plug-ins play in the desktop app only".into())
    }

    fn render(&mut self, _: &Song, _: &RenderRequest) -> Result<Rendered, String> {
        Err(
            "in the browser the export renders in the page's export worker: hand it song_messages"
                .into(),
        )
    }

    fn poll(&mut self) {
        for m in self.link.port.receive() {
            match m {
                Incoming::Sample { reference, id } => {
                    if let Some(s) = self.link.refs.remove(&reference) {
                        self.link.ids.insert(s, id);
                    }
                    self.link.release();
                }
                Incoming::Status(s) => {
                    let st = status::read(&s);
                    self.link.port.post(Outgoing::StatusBack(s));
                    let Some(st) = st else { continue };
                    // A status from before the engine saw our last seek: skipped.
                    if st.seq != self.seq {
                        continue;
                    }
                    self.transport.position = st.position;
                    self.transport.counting = st.counting > 0.0;
                    self.session = st.session;
                    self.returns_session = st.returns_session;
                    self.at = self.link.port.now();
                    // Peaks are held until read.
                    let m = &mut self.meters;
                    let hold = |a: &mut Vec<f32>, b: &[f32]| {
                        a.resize(b.len().max(a.len()), 0.0);
                        for (x, y) in a.iter_mut().zip(b) {
                            *x = x.max(*y);
                        }
                    };
                    hold(&mut m.tracks, &st.meters.tracks);
                    hold(&mut m.returns, &st.meters.returns);
                    m.reductions = st.meters.reductions;
                    m.master = [
                        m.master[0].max(st.meters.master[0]),
                        m.master[1].max(st.meters.master[1]),
                    ];
                    m.master_reductions = st.meters.master_reductions;
                    m.loudness = st.meters.loudness;
                }
                Incoming::Takes(t) => {
                    self.asked_takes = false;
                    self.takes.extend(t);
                }
                Incoming::Other(_) => {}
            }
        }
        self.link.flush();
    }
}
