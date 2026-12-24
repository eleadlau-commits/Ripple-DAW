//! The bridge on the desktop: ripple-native's [`Backend`] in process (the page's engine side,
//! without the page: the sync's messages go to it as `ripple_native::Msg` values, never as
//! text), the engine on the audio interface ([`audio::Audio`]), on the simulated one (feature
//! `sim`), or pulled by hand ([`NativeBridge::manual`]: tests, offline work).

use crate::media::Audio;
use crate::msg::EngineMsg;
use crate::sync::{Sink, SongChange, SongSync, RETURNS};
use crate::{
    live_message, AudioRequest, AudioSetup, EngineBridge, LiveTarget, Meters, PluginClass,
    PluginParam, PluginStatus, PluginWindow, RenderRequest, Rendered, SampleId, Song, Take,
    TrackInput, Transport, WindowParent,
};
use ripple_engine::{Config, Engine};
use ripple_native::{audio, Backend, Msg};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Where the engine runs.
// One per bridge, never moved about: the device's size (Windows' ASIO and WASAPI state) costs nothing.
#[allow(clippy::large_enum_variant)]
enum Output {
    /// Held here, run by [`NativeBridge::process`].
    Manual(Box<Engine>),
    /// On an audio interface.
    Device(audio::Audio),
    /// On the simulated interface.
    #[cfg(feature = "sim")]
    Sim(ripple_native::sim::Loopback),
    /// Gone (stopped).
    #[cfg_attr(not(feature = "sim"), allow(dead_code))]
    None,
}

/// The backend as the sync's sink: each message handled at once.
struct Handler<'a> {
    backend: &'a mut Backend,
    /// A manual engine takes its commands now and then, so a big sync never fills the queue.
    engine: Option<&'a mut Engine>,
    sent: usize,
    /// Why plug-ins didn't load, by (lane, slot): the answers to their `plugin` messages.
    plugin_errors: &'a mut HashMap<(usize, i32), String>,
}

impl Sink for Handler<'_> {
    fn send(&mut self, m: EngineMsg) {
        let _ = self.ask(m);
    }
    fn ask(&mut self, m: EngineMsg) -> Option<serde_json::Value> {
        let mut answer = None;
        if let Some(msg) = m.to_native() {
            answer = self.backend.handle(msg);
            if let Some(a) = answer.as_ref().filter(|a| a["type"] == "plugin") {
                if let (Some(t), Some(sl)) = (a["track"].as_u64(), a["slot"].as_i64()) {
                    let key = (t as usize, sl as i32);
                    match a["error"].as_str() {
                        Some(e) => {
                            self.plugin_errors.insert(key, e.to_string());
                        }
                        None => {
                            self.plugin_errors.remove(&key);
                        }
                    }
                }
            }
        }
        self.sent += 1;
        if self.sent.is_multiple_of(4096) {
            if let Some(e) = self.engine.as_deref_mut() {
                e.process(&mut [], &mut []);
                self.backend.collect();
            }
        }
        answer
    }
    fn add_sample(&mut self, audio: Audio) -> SampleId {
        self.backend.add_sample(audio.left, audio.right)
    }
    fn relane(&mut self, to: &[u32]) -> bool {
        self.backend.relane(to)
    }
    fn native(&self) -> bool {
        true
    }
}

/// Records an offline song's messages (an export), its samples added to the live backend
/// (which the offline engine shares).
struct Recorder<'a> {
    backend: &'a mut Backend,
    messages: Vec<Msg>,
}

impl Sink for Recorder<'_> {
    fn send(&mut self, m: EngineMsg) {
        if let Some(msg) = m.to_native() {
            self.messages.push(msg);
        }
    }
    fn add_sample(&mut self, audio: Audio) -> SampleId {
        self.backend.add_sample(audio.left, audio.right)
    }
    fn relane(&mut self, _: &[u32]) -> bool {
        false
    }
    fn native(&self) -> bool {
        true
    }
}

/// The bridge to the desktop's native engine.
pub struct NativeBridge {
    // The engine goes first, then the backend: plug-ins' audio halves before their control
    // halves and modules (dropped the other way round, a loaded plug-in's processor outlived
    // its module).
    output: Output,
    backend: Backend,
    sync: SongSync,
    status: Arc<ripple_engine::Status>,
    tracks: usize,
    /// The record switch as the UI last set it.
    recording: bool,
    /// Recording was switched on since the takes were last ended and handed out.
    unfinished: bool,
    /// Why plug-ins didn't load, by (lane, slot).
    plugin_errors: HashMap<(usize, i32), String>,
    /// The CPU meters, made at the first read (they allocate once).
    cpu: Option<ripple_engine::cpu::Meters>,
    /// The browser's preview playing on the cue bus (its sample, freed when the next one
    /// comes).
    cue: Option<u32>,
    /// MIDI outputs, MIDI clock out and Link (made at the first use: they start threads).
    sync_side: Option<ripple_native::sync::Sync>,
    /// Link's news read at [`EngineBridge::poll`], not yet asked for.
    link_events: Vec<crate::LinkEvent>,
    /// Controller messages not yet asked for ([`NativeBridge::push_control`]).
    controls: Vec<crate::ControlMsg>,
    /// Polls since the MIDI outputs were last looked for.
    polls: u32,
    /// The MIDI keyboards (N6: `midi_in`), once started.
    midi: Option<crate::midi_in::NativeMidi>,
    /// The analyser the faces' spectra are read with (made at the first read), its frames
    /// and its bands.
    analyser: Option<Analyser>,
}

/// An FFT analyser with room to read the output or a probe (allocated once).
struct Analyser {
    spectrum: Box<ripple_engine::master::Spectrum>,
    frames: Vec<f32>,
    bands: Vec<f32>,
}

impl Analyser {
    fn new() -> Self {
        use ripple_engine::master::{Spectrum, BANDS, SCOPE};
        Analyser {
            spectrum: Box::new(Spectrum::new()),
            frames: vec![0.0; SCOPE],
            bands: vec![0.0; BANDS],
        }
    }
    fn bands(&mut self) -> Vec<f32> {
        self.spectrum.analyse(&self.frames, &mut self.bands);
        self.bands.clone()
    }
}

impl NativeBridge {
    fn with(backend: Backend, output: Output, tracks: usize) -> Self {
        let status = backend.engine_status();
        NativeBridge {
            backend,
            output,
            sync: SongSync::new(),
            status,
            tracks,
            recording: false,
            unfinished: false,
            plugin_errors: HashMap::new(),
            cpu: None,
            cue: None,
            sync_side: None,
            link_events: Vec::new(),
            controls: Vec::new(),
            polls: 0,
            midi: None,
            analyser: None,
        }
        .with_midi()
    }

    /// Starts the MIDI inputs, timed against the interface's callbacks (a manual engine: a
    /// clock that never moves).
    fn with_midi(mut self) -> Self {
        let clock = match &self.output {
            Output::Device(a) => a.shared.clone(),
            #[cfg(feature = "sim")]
            Output::Sim(l) => l.shared.clone(),
            _ => Arc::new(audio::Shared::default()),
        };
        self.midi = crate::midi_in::NativeMidi::start(&mut self.backend, clock);
        self
    }

    /// Plays one MIDI message as the input named `device` would (the simulated keyboard:
    /// what a port's callback does with it).
    pub fn feed_midi(&mut self, device: &str, msg: &[u8]) {
        if let Some(m) = &mut self.midi {
            m.feed(device, msg);
        }
    }

    /// A controller's message, for the UI's next [`EngineBridge::take_controls`] (the MIDI
    /// inputs hand them here; tests too).
    pub fn push_control(&mut self, m: crate::ControlMsg) {
        if self.controls.len() < 4096 {
            self.controls.push(m);
        }
    }

    /// The sync side (MIDI outputs, clock out, Link), started at the first ask: on the audio
    /// interface's clock where there is one.
    fn sync_side(&mut self) -> &mut ripple_native::sync::Sync {
        if self.sync_side.is_none() {
            let shared = match &self.output {
                Output::Device(a) => a.shared.clone(),
                #[cfg(feature = "sim")]
                Output::Sim(l) => l.shared.clone(),
                _ => Arc::new(audio::Shared::default()),
            };
            let mut outputs = ripple_native::midi::MidiOutputs::default();
            let _ = outputs.refresh();
            self.sync_side = Some(ripple_native::sync::Sync::start(
                self.status.clone(),
                shared,
                outputs,
            ));
        }
        self.sync_side.as_mut().expect("made above")
    }

    /// The engine held here, run by [`NativeBridge::process`] (no audio device): the desktop
    /// app's size.
    pub fn manual() -> Self {
        Self::manual_with(ripple_native::config(1024))
    }

    /// As [`NativeBridge::manual`], at another size (tests use fewer tracks).
    pub fn manual_with(config: Config) -> Self {
        let tracks = config.tracks;
        let (backend, engine) = Backend::new(config);
        Self::with(backend, Output::Manual(Box::new(engine)), tracks)
    }

    /// The engine on the audio interface named like `device` (or the default), `buffer`
    /// frames a callback, its inputs open with `record`.
    pub fn open(device: Option<&str>, buffer: u32, record: bool) -> Result<Self, String> {
        let config = ripple_native::config(buffer.max(1024) as usize);
        let tracks = config.tracks;
        let (backend, engine) = Backend::new(config);
        let a = audio::Audio::start(device, audio::Options { buffer, record }, engine)?;
        Ok(Self::with(backend, Output::Device(a), tracks))
    }

    /// The engine on the simulated interface (no hardware: tests and CI).
    #[cfg(feature = "sim")]
    pub fn simulated(config: Config, options: ripple_native::sim::Options) -> Self {
        Self::simulated_with_inputs(config, options, Vec::new())
    }

    /// [`NativeBridge::simulated`] with something played into its inputs (a channel each).
    #[cfg(feature = "sim")]
    pub fn simulated_with_inputs(
        config: Config,
        options: ripple_native::sim::Options,
        inputs: Vec<Vec<f32>>,
    ) -> Self {
        let tracks = config.tracks;
        let (backend, engine) = Backend::new(config);
        let l = ripple_native::sim::Loopback::start(engine, options, inputs);
        Self::with(backend, Output::Sim(l), tracks)
    }

    /// The simulated interface: device frames played so far, and (once stopped) what it played.
    #[cfg(feature = "sim")]
    pub fn sim_frames(&self) -> u64 {
        match &self.output {
            Output::Sim(l) => l.frames(),
            _ => 0,
        }
    }

    /// Stops the simulated interface: what it played (left, right).
    #[cfg(feature = "sim")]
    pub fn stop_sim(&mut self) -> Option<Audio> {
        match std::mem::replace(&mut self.output, Output::None) {
            Output::Sim(l) => {
                let (engine, cap, _) = l.stop();
                self.output = Output::Manual(Box::new(engine));
                let mut out = cap.output.into_iter();
                Some(Audio {
                    left: out.next().unwrap_or_default(),
                    right: out.next().unwrap_or_default(),
                })
            }
            o => {
                self.output = o;
                None
            }
        }
    }

    /// Runs a manual engine for `frames` frames (blocks of 128): what it played.
    pub fn process(&mut self, frames: usize) -> Audio {
        let mut out = Audio {
            left: vec![0.0; frames],
            right: vec![0.0; frames],
        };
        if let Output::Manual(e) = &mut self.output {
            let mut at = 0;
            while at < frames {
                let n = 128.min(frames - at);
                e.process(&mut out.left[at..at + n], &mut out.right[at..at + n]);
                at += n;
            }
        }
        self.backend.collect();
        out
    }

    /// The backend (what the bridge doesn't cover yet goes to it directly).
    pub fn backend(&mut self) -> &mut Backend {
        &mut self.backend
    }

    /// The sync's memory (tests).
    pub fn sync_state(&self) -> &SongSync {
        &self.sync
    }

    fn run<R>(&mut self, f: impl FnOnce(&mut SongSync, &mut Handler) -> R) -> R {
        let engine = match &mut self.output {
            Output::Manual(e) => Some(&mut **e),
            _ => None,
        };
        let mut h = Handler {
            backend: &mut self.backend,
            engine,
            sent: 0,
            plugin_errors: &mut self.plugin_errors,
        };
        f(&mut self.sync, &mut h)
    }

    fn send(&mut self, m: EngineMsg) {
        self.run(|_, h| h.send(m));
    }

    fn shared(&self) -> Option<&audio::Shared> {
        match &self.output {
            Output::Device(a) => Some(&a.shared),
            #[cfg(feature = "sim")]
            Output::Sim(l) => Some(&l.shared),
            _ => None,
        }
    }
}

impl EngineBridge for NativeBridge {
    fn open_song(&mut self, song: &Song) {
        self.run(|s, h| s.open(song, h));
    }
    fn song_changed(&mut self, song: &Song, change: &SongChange) {
        self.run(|s, h| s.sync(song, change, h));
    }
    fn add_media(&mut self, id: &str, audio: Audio) {
        self.run(|s, h| {
            s.add_media(h, id, audio);
        });
    }
    fn skipped(&self) -> Vec<String> {
        self.sync.skipped.clone()
    }
    fn load_ara(&mut self, factory: &str, archive: &str, bytes: &[u8]) {
        self.sync.load_ara(factory, archive, bytes);
    }
    fn ara_archives(&mut self) -> Vec<crate::ara::AraArchive> {
        let Some(a) = self.backend.handle(Msg::Araarchive) else {
            return Vec::new();
        };
        a["list"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| {
                let s = |k: &str| x[k].as_str().unwrap_or("").to_string();
                Some(crate::ara::AraArchive {
                    factory: s("factory"),
                    name: s("name"),
                    archive: s("archive"),
                    bytes: crate::media::base64(x["data"].as_str()?)?,
                })
            })
            .collect()
    }
    fn ara_lanes(&self, song: &Song) -> Vec<(usize, i32)> {
        self.sync.ara_lanes(song)
    }

    fn play(&mut self) {
        self.send(EngineMsg::Play);
    }
    fn stop(&mut self) {
        self.send(EngineMsg::Stop);
    }
    fn locate(&mut self, frame: u64) {
        self.send(EngineMsg::Seek { frame, seq: 0 });
    }
    fn preview_loop(&mut self, range: Option<(u64, u64)>) {
        let (start, end) = range.unwrap_or((0, 0));
        self.send(EngineMsg::Loop { start, end });
        self.sync.forget_transport();
    }
    fn preview_tempo(&mut self, bpm: f64) {
        let m = self.sync.preview_timing(bpm);
        self.send(m);
        self.sync.forget_transport();
    }
    fn preview(&mut self, audio: Option<Audio>, gain: f32) {
        let id = audio.map(|a| self.backend.add_sample(a.left, a.right));
        self.backend.handle(Msg::Cue {
            sample: id.map_or(-1, i64::from),
            gain,
        });
        if let Some(old) = std::mem::replace(&mut self.cue, id) {
            self.backend.handle(Msg::Free { sample: old });
        }
    }
    fn end_preview(&mut self, song: &Song) {
        self.sync.forget_transport();
        self.run(|s, h| s.sync_all(song, h));
    }
    fn set_cue_out(&mut self, pair: u8) {
        self.backend.handle(Msg::Cueout { pair });
    }
    fn set_metronome(&mut self, on: bool) {
        self.send(EngineMsg::Metronome { on });
    }
    fn set_count_in(&mut self, frames: u64) {
        self.send(EngineMsg::CountIn { frames });
    }

    fn transport(&self) -> Transport {
        let s = &self.status;
        Transport {
            playing: s.playing(),
            position: s.position() as f64,
            counting: s.counting() > 0,
            recording: s.recording(),
        }
    }
    fn meters(&mut self) -> Meters {
        let s = &self.status;
        let n = self.sync.lanes().min(self.tracks);
        // N7f: the true power (frames first: a block landing between counts in the next read).
        let frames = s.take_power_frames();
        let mean = |sum: f64| {
            if frames == 0 {
                0.0
            } else {
                (sum / frames as f64) as f32
            }
        };
        let power = crate::Powers {
            tracks: (0..n).map(|t| mean(s.take_track_power(t))).collect(),
            returns: (0..RETURNS)
                .map(|r| mean(s.take_track_power(ripple_engine::RETURN_LANE + r)))
                .collect(),
            master: s.take_master_power().map(mean),
        };
        Meters {
            power: (frames > 0).then_some(power),
            tracks: (0..n).map(|t| s.take_track_peak(t)).collect(),
            reductions: (0..n).map(|t| s.take_track_reduction(t)).collect(),
            returns: (0..RETURNS).map(|r| s.take_return_peak(r)).collect(),
            master: s.take_master_peak(),
            master_reductions: s.take_master_reduction(),
            loudness: s.loudness(),
        }
    }

    fn spectrum(&mut self) -> Option<Vec<f32>> {
        let a = self.analyser.get_or_insert_with(Analyser::new);
        self.status.scope(&mut a.frames);
        Some(a.bands())
    }
    fn device_spectrum(&mut self, device: &str) -> Option<Vec<f32>> {
        let p = self.sync.probe(device)? as usize;
        let a = self.analyser.get_or_insert_with(Analyser::new);
        ripple_engine::kinds::spectrum::read_probe(p.checked_sub(1)?, &mut a.frames);
        Some(a.bands())
    }
    fn device_pitch(&mut self, device: &str) -> Option<(f32, f32)> {
        let p = self.sync.probe(device)? as usize;
        let a = self.analyser.get_or_insert_with(Analyser::new);
        ripple_engine::kinds::spectrum::read_probe(p.checked_sub(1)?, &mut a.frames);
        ripple_engine::kinds::tuner::pitch_of(&a.frames)
    }

    fn cpu(&mut self) -> Option<crate::CpuLoads> {
        let st = self.status.clone();
        let m = self
            .cpu
            .get_or_insert_with(|| ripple_engine::cpu::Meters::new(&st));
        m.update(&st);
        let n = self.sync.lanes().min(self.tracks);
        Some(crate::CpuLoads {
            load: m.load(),
            tracks: (0..n).map(|t| m.lane(t, &st)).collect(),
            returns: (0..RETURNS)
                .map(|r| m.lane(ripple_engine::RETURN_LANE + r, &st))
                .collect(),
            master: m.lane(ripple_engine::MASTER_TRACK, &st),
        })
    }

    fn live(&mut self, target: &LiveTarget, value: f64) -> bool {
        let m = match target {
            LiveTarget::Send { lane, send } => self.sync.live_send(*lane, *send, value as f32),
            LiveTarget::Device {
                lane,
                device,
                field,
            } => self.sync.live_device(*lane, device, field, value),
            t => live_message(t, value),
        };
        let Some(m) = m else { return false };
        self.sync.forget_live(target);
        self.send(m);
        true
    }
    fn override_automation(&mut self, song: &Song, lane: usize, key: Option<&str>, on: bool) {
        let changed = match key {
            Some(k) => self.sync.set_overridden(lane, k, on),
            None => self.sync.clear_overridden(),
        };
        if changed {
            self.run(|s, h| s.sync_all(song, h));
        }
    }
    fn end_live(&mut self, song: &Song, target: &LiveTarget) {
        self.sync.forget_live(target);
        self.run(|s, h| s.sync_all(song, h));
    }
    fn launch_slot(&mut self, lane: usize, scene: usize, at: u64) {
        self.send(SongSync::launch_slot(lane, scene, at, None));
    }
    fn stop_slot(&mut self, lane: usize, at: u64) {
        self.send(SongSync::stop_slot(lane, at));
    }
    fn back_to_arrangement(&mut self) {
        self.send(SongSync::back_to_arrangement());
    }
    fn launch_slot_from(&mut self, lane: usize, scene: usize, at: u64, origin: Option<u64>) {
        self.send(SongSync::launch_slot(lane, scene, at, origin));
    }
    fn repeat_slot(&mut self, lane: usize, scene: Option<usize>, quant: [f64; 2]) {
        self.send(SongSync::repeat_slot(lane, scene, quant));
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
        self.run(|s, h| s.launch_slot_as(song, h, lane, scene, at, origin, gain, take));
    }
    fn slot_state(&self, lane: usize) -> Option<crate::SlotState> {
        let v = self.status.session(lane);
        let row = |s: Option<u16>| s.map(usize::from);
        Some(crate::SlotState {
            active: v.active,
            launches: v.launches,
            playing: v.playing.map(|p| crate::SlotPlaying {
                scene: row(p.scene),
                base: p.base,
                start: p.start,
                loop_start: p.loop_start,
                loop_len: p.loop_len,
            }),
            next: v.next.map(|n| crate::SlotNext {
                scene: row(n.scene),
                stop: n.stop,
                at: n.at,
                auto: n.auto,
                follow: n.follow,
            }),
        })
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
    }

    fn audio_devices(&self) -> Vec<String> {
        audio::device_names().unwrap_or_default()
    }
    fn audio_setup(&self) -> Option<AudioSetup> {
        let sh = self.shared()?;
        let ms = |ns: u64| (ns > 0).then(|| ns as f64 / 1e6);
        let (device, buffer) = match &self.output {
            Output::Device(a) => (a.device_name(), a.options.buffer),
            #[cfg(feature = "sim")]
            Output::Sim(l) => ("Simulated interface".to_string(), l.options.block),
            _ => return None,
        };
        Some(AudioSetup {
            device,
            buffer,
            in_ms: ms(sh.in_latency_ns.load(Ordering::Relaxed)),
            out_ms: ms(sh.out_latency_ns.load(Ordering::Relaxed)),
            outputs: sh.out_channels.load(Ordering::Relaxed),
            late: sh.late.load(Ordering::Relaxed),
        })
    }
    fn audio_route(&self) -> Option<String> {
        match &self.output {
            Output::Device(a) => Some(a.route()),
            _ => None,
        }
    }
    fn restart_audio(&mut self) -> Result<(), String> {
        match &mut self.output {
            Output::Device(a) => a.restart(),
            _ => Err("no audio interface is open (a manual or simulated engine)".into()),
        }
    }
    fn stop_all_sound(&mut self) {
        self.backend.stop_all_sound();
    }
    fn set_audio(&mut self, request: &AudioRequest) -> Result<Option<String>, String> {
        let Output::Device(a) = &mut self.output else {
            return Err("no audio interface is open (a manual or simulated engine)".into());
        };
        if let Some(d) = &request.device {
            a.set_device(d)?;
        }
        if let Some(b) = request.buffer {
            a.set_buffer(b)?;
        }
        // Opened for playback only (its inputs refused): said, never a silent fallback.
        Ok(a.inputs_note())
    }

    fn listen(&mut self, lane: usize, input: Option<TrackInput>) {
        self.send(EngineMsg::Input {
            track: lane,
            channel: input.map(|i| i.channel as i32),
            stereo: input.is_some_and(|i| i.stereo),
        });
    }
    fn audio_inputs(&self) -> u32 {
        self.shared()
            .map_or(0, |sh| sh.in_channels.load(Ordering::Relaxed))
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
    }
    fn record(&mut self, on: bool) {
        self.recording = on;
        self.unfinished |= on;
        self.send(EngineMsg::Record { on });
    }
    fn take_note(&mut self) -> Option<String> {
        let report = self.backend.take_report();
        let device = self.audio_setup().map(|s| s.device).unwrap_or_default();
        let inputs = self.audio_inputs() as usize;
        ripple_native::recording::take_note(
            report,
            &device,
            inputs,
            &self.backend.armed_inputs(),
            &[],
        )
    }
    fn arm_notes(&mut self, lane: usize, on: bool) {
        self.send(EngineMsg::Input {
            track: lane,
            channel: None,
            stereo: false,
        });
        self.send(EngineMsg::Arm { track: lane, on });
    }
    fn set_midi_targets(&mut self, lanes: &[usize]) {
        self.backend.handle(Msg::Miditargets {
            tracks: lanes.to_vec(),
        });
    }
    fn take_midi(&mut self) -> Vec<crate::MidiIn> {
        self.midi.as_mut().map_or(Vec::new(), |m| m.take())
    }
    fn midi_ports(&mut self) -> crate::MidiPorts {
        match &mut self.midi {
            Some(m) => m.ports(),
            None => crate::MidiPorts {
                error: Some("the MIDI input is taken".into()),
                ..Default::default()
            },
        }
    }
    fn set_midi_off(&mut self, off: Vec<String>) {
        if let Some(m) = &mut self.midi {
            m.set_off(off);
        }
    }
    fn set_mpe(&mut self, on: bool) {
        if let Some(m) = &mut self.midi {
            m.set_mpe(on);
        }
    }
    fn mpe(&self) -> bool {
        self.midi.as_ref().is_some_and(|m| m.mpe())
    }
    fn take_midi_clock(&mut self) -> Vec<crate::MidiClock> {
        self.midi.as_mut().map_or(Vec::new(), |m| m.take_clock())
    }
    fn nudge_phase(&mut self, frames: i64) {
        if frames != 0 {
            let _ = self.backend.handle(Msg::Nudge {
                frames: frames as f64,
            });
        }
    }
    fn take_recordings(&mut self) -> Vec<Take> {
        // While recording plays, the takes are still being written: handing them out now
        // would cut them into pieces.
        if self.recording && self.status.playing() {
            return Vec::new();
        }
        let takes = if self.unfinished && !self.recording {
            // Recording ended: the engine turns the switch off first, so no take is cut while
            // it still writes it (gaps-found 5). A manual engine takes its commands now.
            if let Output::Manual(e) = &mut self.output {
                e.process(&mut [], &mut []);
            }
            self.unfinished = false;
            self.backend.finish_takes()
        } else {
            self.backend.take_takes()
        };
        takes
            .into_iter()
            .map(|r| Take {
                lane: r.track,
                start: r.start,
                audio: Audio {
                    left: r.sample.left,
                    right: r.sample.right,
                },
            })
            .collect()
    }

    unsafe fn open_plugin_window(
        &mut self,
        lane: usize,
        slot: i32,
        parent: WindowParent,
    ) -> Result<PluginWindow, String> {
        if let Some(r) = self.backend.open_sandboxed_editor(lane, slot, parent.0) {
            return r.map(|_| PluginWindow {
                name: String::new(),
                size: (0, 0),
                handle: None,
            });
        }
        if parent.0 == 0 {
            return Err("no window to open the plug-in in".into());
        }
        // SAFETY: the caller's (this method's contract): `parent` is a live window of theirs,
        // on the UI thread.
        let (editor, size, name) = unsafe {
            self.backend.open_editor(
                lane,
                slot,
                parent.0 as *mut std::ffi::c_void,
                Box::new(|_, _| {}),
            )
        }?;
        Ok(PluginWindow {
            name,
            size,
            handle: Some(Box::new(editor)),
        })
    }

    fn plugin_list(&mut self) -> Vec<PluginClass> {
        let Some(answer) = self.backend.handle(Msg::Plugins) else {
            return Vec::new();
        };
        let s = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
        answer["list"]
            .as_array()
            .map(|l| {
                l.iter()
                    .map(|p| PluginClass {
                        path: s(&p["path"]),
                        cid: s(&p["cid"]),
                        name: s(&p["name"]),
                        vendor: s(&p["vendor"]),
                        categories: s(&p["categories"]),
                        instrument: p["instrument"].as_bool().unwrap_or(false),
                        error: p["error"].as_str().map(String::from),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn plugin_status(&self, lane: usize, slot: i32) -> Option<PluginStatus> {
        if let Some(e) = self.plugin_errors.get(&(lane, slot)) {
            return Some(PluginStatus {
                error: Some(e.clone()),
                ..PluginStatus::default()
            });
        }
        let p = self
            .backend
            .plugin_states()
            .into_iter()
            .find(|p| (p.track, p.slot) == (lane, slot))?;
        Some(PluginStatus {
            name: p.name,
            sandboxed: p.sandboxed,
            crashed: p.crashed,
            late: p.late,
            latency: p.latency,
            editor: p.editor,
            error: None,
        })
    }

    fn plugin_params(&mut self, lane: usize, slot: i32) -> Vec<PluginParam> {
        self.backend
            .plugin_params(lane, slot)
            .into_iter()
            .map(|(q, text)| PluginParam {
                id: q.id,
                name: q.name,
                units: q.units,
                steps: q.steps,
                default: q.default,
                value: q.value,
                text,
            })
            .collect()
    }

    fn plugin_state(&mut self, lane: usize, slot: i32) -> Option<Vec<u8>> {
        self.backend.plugin_state(lane, slot)
    }
    fn take_plugin_edits(&mut self) -> Vec<crate::PluginEdit> {
        self.backend
            .take_edits()
            .iter()
            .filter_map(|e| {
                Some(crate::PluginEdit {
                    lane: e["track"].as_u64()? as usize,
                    slot: e["slot"].as_i64()? as i32,
                    id: e["id"].as_u64()? as u32,
                    value: e["value"].as_f64(),
                    gesture: match e["gesture"].as_str()? {
                        "begin" => crate::EditGesture::Begin,
                        "end" => crate::EditGesture::End,
                        _ => crate::EditGesture::Move,
                    },
                })
            })
            .collect()
    }
    fn set_plugin_sandbox(&mut self, on: bool) {
        self.backend.handle(Msg::Sandbox { on });
    }
    fn set_stable_plugins(&mut self, ids: Option<Vec<String>>) {
        self.sync.stable_in_app = ids.map(|v| v.into_iter().collect());
    }
    fn reload_plugins(&mut self, song: &Song, which: Option<(usize, i32)>) {
        self.sync.forget_plugins(which);
        self.run(|s, h| s.sync_all(song, h));
    }
    fn set_patch_isolation(&mut self, on: bool) -> Vec<String> {
        self.backend
            .handle(Msg::Pdisolate { on })
            .and_then(|a| {
                a["failed"].as_array().map(|l| {
                    l.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
            })
            .unwrap_or_default()
    }

    fn render(&mut self, song: &Song, request: &RenderRequest) -> Result<Rendered, String> {
        let mut fresh = SongSync::new();
        fresh.share_media(&self.sync);
        let mut rec = Recorder {
            backend: &mut self.backend,
            messages: vec![Msg::Arrangement],
        };
        fresh.open(song, &mut rec);
        let messages = rec.messages;
        let (offline, mut engine) = self.backend.offline(messages, request.start);
        let (left, right) = ripple_native::render(&mut engine, request.frames, |_| {});
        drop(engine); // its plug-ins' audio halves, before their control halves
        drop(offline);
        Ok(Rendered {
            audio: Audio { left, right },
        })
    }

    fn render_track(
        &mut self,
        song: &Song,
        request: &RenderRequest,
        lane: usize,
    ) -> Result<Rendered, String> {
        let mut fresh = SongSync::new();
        fresh.share_media(&self.sync);
        fresh.freezing = Some(lane);
        let mut rec = Recorder {
            backend: &mut self.backend,
            messages: vec![Msg::Arrangement],
        };
        fresh.open(song, &mut rec);
        let messages = rec.messages;
        let (offline, mut engine) = ripple_native::export::OfflineBuild::new(
            self.backend.offline_parts(),
            messages,
            request.start,
        )
        .with_stems(vec![lane])
        .finish();
        let (_, stems) =
            ripple_native::export::render_export_stems(&mut engine, request.frames, |_| {});
        drop(engine);
        drop(offline);
        let stem = stems
            .into_iter()
            .next()
            .ok_or_else(|| "the track wasn't tapped".to_string())?;
        let n = stem.frames();
        let (mut left, mut right) = (vec![0.0; n], vec![0.0; n]);
        stem.read(0, 0, &mut left);
        stem.read(1, 0, &mut right);
        Ok(Rendered {
            audio: Audio { left, right },
        })
    }

    fn render_stems(
        &mut self,
        song: &Song,
        request: &RenderRequest,
        lanes: &[usize],
    ) -> Result<(Rendered, Vec<Rendered>), String> {
        let mut fresh = SongSync::new();
        fresh.share_media(&self.sync);
        let mut rec = Recorder {
            backend: &mut self.backend,
            messages: vec![Msg::Arrangement],
        };
        fresh.open(song, &mut rec);
        let messages = rec.messages;
        let (offline, mut engine) = ripple_native::export::OfflineBuild::new(
            self.backend.offline_parts(),
            messages,
            request.start,
        )
        .with_stems(lanes.to_vec())
        .finish();
        let (master, stems) =
            ripple_native::export::render_export_stems(&mut engine, request.frames, |_| {});
        drop(engine);
        drop(offline);
        let audio = |r: &ripple_native::export::Rendered| {
            let n = r.frames();
            let (mut left, mut right) = (vec![0.0; n], vec![0.0; n]);
            r.read(0, 0, &mut left);
            r.read(1, 0, &mut right);
            Rendered {
                audio: Audio { left, right },
            }
        };
        let out = stems.iter().map(audio).collect::<Vec<_>>();
        if out.len() != lanes.len() {
            return Err("the stems weren't all tapped".into());
        }
        Ok((audio(&master), out))
    }

    fn poll(&mut self) {
        self.backend.collect();
        if let Some(m) = &mut self.midi {
            m.poll();
        }
        if let Output::Device(a) = &mut self.output {
            let _ = a.poll();
            self.backend.set_record_offset(a.shared.record_offset());
        }
        // Link's news and its phase lock's nudges (as the desktop app's tick does).
        if let Some(s) = self.sync_side.as_mut() {
            self.polls += 1;
            if self.polls.is_multiple_of(120) {
                s.refresh();
            }
            for e in s.take_events() {
                if e["type"] == "link" {
                    self.link_events.extend(crate::LinkEvent::of_json(&e));
                }
            }
            if self.link_events.len() > 256 {
                self.link_events.drain(..128);
            }
            let nudge = s.take_nudge();
            if nudge != 0 {
                let _ = self.backend.handle(Msg::Nudge {
                    frames: nudge as f64,
                });
            }
        }
    }

    fn take_controls(&mut self) -> Vec<crate::ControlMsg> {
        std::mem::take(&mut self.controls)
    }

    fn set_mapped(&mut self, list: &[crate::Mapped]) {
        use ripple_native::midi::{MapEntry, MapKind};
        let entries = list
            .iter()
            .map(|m| MapEntry {
                kind: match m.kind {
                    crate::ControlKind::Cc => MapKind::Cc,
                    crate::ControlKind::Note => MapKind::Note,
                    crate::ControlKind::Bend => MapKind::Bend,
                },
                channel: m.channel,
                number: m.number,
                device: m.device.clone(),
            })
            .collect();
        self.backend.midi_mapped().set_entries(entries);
    }

    fn midi_out(&mut self, device: &str, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        if let Ok(mut o) = self.sync_side().outputs.lock() {
            o.send_to(device, data);
        }
    }

    fn set_sync(&mut self, st: &crate::SyncSettings) {
        let s = self.sync_side();
        let outputs = s
            .outputs
            .lock()
            .map(|o| o.names().to_vec())
            .unwrap_or_default();
        s.handle(&serde_json::json!({
            "type": "sync",
            "clockOut": if st.clock_out { outputs } else { Vec::new() },
            "clockDelay": st.clock_delay_ms,
            "quantum": st.quantum,
            "arrange": st.arrange,
            // Arrangement Sync shares starts and stops too (Live 13's Arrangement mode).
            "startStop": st.start_stop || st.arrange,
            "followOnly": st.follow_only,
            "link": st.link,
        }));
    }

    fn link_tempo(&mut self, bpm: f64) {
        self.sync_side()
            .handle(&serde_json::json!({ "type": "linktempo", "bpm": bpm }));
    }

    fn sync_status(&self) -> Option<crate::SyncState> {
        let Some(s) = self.sync_side.as_ref() else {
            return Some(crate::SyncState {
                bpm: 120.0,
                ..Default::default()
            });
        };
        let v = s.status();
        let l = &v["link"];
        Some(crate::SyncState {
            link: l["enabled"].as_bool().unwrap_or(false),
            peers: l["peers"].as_u64().unwrap_or(0) as usize,
            bpm: l["bpm"].as_f64().unwrap_or(120.0),
            error: l["error"].as_str().map(str::to_string),
            outputs: v["outputs"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            clock: v["clock"].as_bool().unwrap_or(false),
        })
    }

    fn take_link_events(&mut self) -> Vec<crate::LinkEvent> {
        std::mem::take(&mut self.link_events)
    }
}
