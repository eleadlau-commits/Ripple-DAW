//! The engine, as the UI sees it: ripple-bridge's [`EngineBridge`] (docs/bridge.md).
//!
//! - the desktop plays through [`ripple_bridge::NativeBridge`] (ripple-native in process: the
//!   audio interface, ASIO on Windows with the `asio` feature; off Windows, where no interface
//!   opens, the simulated one), made by [`desktop`];
//! - the browser plays through [`ripple_bridge::WebBridge`] on today's AudioWorklet engine
//!   (`src/web.rs` makes the node as `app/web/lite/engine.js` does);
//! - [`NullBridge`] plays nothing: the transport's state and a playhead moved by the clock, for
//!   tests that don't need sound, the frame-time bench, and a desktop with no audio at all.
//!
//! The Workspace holds any of them as a [`Bridge`] (an `EngineBridge` that can also be read as
//! itself, so tests reach a `NativeBridge`'s sync memory).

use ripple_bridge::{
    Audio, PluginWindow, RenderRequest, Rendered, Song, Take, TrackInput, WindowParent,
};
pub use ripple_bridge::{
    AudioRequest, AudioSetup, CpuLoads, EngineBridge, LiveTarget, Meters, SongChange, Transport,
    RATE,
};
use std::any::Any;

/// An engine bridge the Workspace holds: any [`EngineBridge`], readable as its own type.
pub trait Bridge: EngineBridge {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: EngineBridge + 'static> Bridge for T {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The buffer sizes offered (frames at 48 kHz), as the desktop app offers them.
pub const BUFFERS: [u32; 5] = [32, 64, 128, 256, 512];
/// The buffer the desktop opens with.
pub const BUFFER: u32 = 128;

/// What the engine is, in a few words for the status line.
pub fn describe(b: &dyn Bridge) -> String {
    if b.as_any().is::<NullBridge>() {
        return "No audio (null engine)".into();
    }
    match b.audio_setup() {
        Some(s) => format!("{}, {} frames", s.device, s.buffer),
        None if cfg!(target_arch = "wasm32") => "Browser audio".into(),
        None => "Engine (no audio interface)".into(),
    }
}

/// The first-run flow's "In use" line (`app/web/lite/report.js` `audioInUse`): the driver and
/// buffer actually playing, or the browser's output (`browser`: its output latency in ms once
/// the sound runs, `None` before), or why there is none.
pub fn in_use_line(setup: Option<&AudioSetup>, browser: Option<Option<f64>>) -> String {
    if let Some(out) = browser {
        return match out {
            None => "In use: the system output at 48 kHz, once the sound starts.".into(),
            Some(ms) if ms > 0.0 => format!(
                "In use: the system output, 48 kHz, about {ms:.0} ms out. The browser sets the buffer."
            ),
            Some(_) => "In use: the system output, 48 kHz. The browser sets the buffer.".into(),
        };
    }
    let Some(s) = setup else {
        return "No audio interface is open. Install your interface\u{2019}s ASIO driver (or ASIO4ALL), then choose it here.".into();
    };
    let ms = |f: u32| format!("{:.1} ms", f as f64 / 48.0);
    let mut line = format!(
        "In use: {}, {} frames ({}) at 48 kHz",
        s.device,
        s.buffer,
        ms(s.buffer)
    );
    if let Some(out) = s.out_ms.filter(|m| *m > 0.0) {
        line.push_str(&format!(", {out:.1} ms out"));
    }
    line.push('.');
    if s.late > 0 {
        line.push_str(&format!(
            " {} late {} so far.",
            s.late,
            if s.late == 1 { "block" } else { "blocks" }
        ));
    }
    line
}

/// The desktop's engine: the audio interface named `device` (or the default) at `buffer`
/// frames; where none opens, the simulated interface off Windows (so the app and its tests run
/// on a machine with no sound card), else the null engine. With a note for the status line
/// when the interface didn't open.
#[cfg(not(target_arch = "wasm32"))]
pub fn desktop(device: Option<&str>, buffer: u32) -> (Box<dyn Bridge>, Option<String>) {
    match ripple_bridge::NativeBridge::open(device, buffer, true) {
        Ok(b) => (Box::new(b), None),
        Err(e) => {
            #[cfg(not(windows))]
            {
                let b = simulated(buffer);
                (
                    b,
                    Some(format!(
                        "No audio interface ({e}): playing on a simulated one"
                    )),
                )
            }
            #[cfg(windows)]
            {
                (
                    Box::new(NullBridge::default()),
                    Some(format!("No audio interface: {e}")),
                )
            }
        }
    }
}

/// The engine on the simulated interface (real-time paced, its sound discarded): Linux with no
/// sound card, and the tests.
#[cfg(all(not(windows), not(target_arch = "wasm32")))]
pub fn simulated(buffer: u32) -> Box<dyn Bridge> {
    let config = ripple_native::config(1024);
    let options = ripple_native::sim::Options {
        capture: 0,
        ..ripple_native::sim::Options::at(buffer.clamp(32, 512))
    };
    Box::new(ripple_bridge::NativeBridge::simulated(config, options))
}

/// An engine that plays nothing: the transport's state, the playhead moved by the clock while
/// playing, and a count of what it was sent (tests read it).
#[derive(Debug, Default)]
pub struct NullBridge {
    pub transport: Transport,
    pub opened: usize,
    pub ops_seen: usize,
    pub metronome: bool,
    /// The armed tracks and the input each listens to.
    pub armed: std::collections::BTreeMap<usize, TrackInput>,
    /// Live changes and notes sent, in order (tests read them).
    pub lives: Vec<(LiveTarget, f64)>,
    pub notes: Vec<(usize, u8, f32)>,
    /// Session View calls, in order (tests read them): `launch lane row at [origin]`,
    /// `stop lane at`, `repeat lane row|off`, `arrangement`.
    pub session: Vec<String>,
    /// Simulated VST3 plug-ins (tests of the plug-in cards off Windows): `None` has none.
    pub plugins: Option<SimPlugins>,
    /// The meters it reports (tests and the mixer's frame gate): as set, or, with `wobble`,
    /// each read moved along a little (every strip's meter moves every frame).
    pub levels: Meters,
    pub wobble: bool,
    /// The CPU meters it reports (none: it measures nothing).
    pub loads: Option<ripple_bridge::CpuLoads>,
    /// The browser's previews, in order: each one's frames and gain (None: stopped).
    pub previews: Vec<Option<(usize, f32)>>,
    /// Simulated controllers, MIDI outputs and Link (N6 surfaces: `link::SimSync`).
    pub sim: crate::link::SimSync,
    /// Recording (N6, tests): the instrument tracks armed for notes, the MIDI targets last
    /// set, the count-in's frames, takes handed out once recording is off, MIDI played.
    pub armed_notes: std::collections::BTreeSet<usize>,
    pub midi_targets: Vec<usize>,
    pub count_in: u64,
    pub takes: Vec<Take>,
    pub midi_in: Vec<ripple_bridge::MidiIn>,
    /// Simulated MIDI inputs and the ones switched off (N7a: remembered between launches).
    pub midi_inputs: Vec<String>,
    pub midi_off: Vec<String>,
    /// The output's spectrum it reports (N7b faces: tests and the devices' frame gate), and
    /// every Spectrum device's (None: it measures nothing). Moved along with `wobble`.
    pub spectrum: Option<Vec<f32>>,
    /// N7f: Cue Out as last set (None: never).
    pub cue_out: Option<u8>,
    reads: u64,
    #[cfg(not(target_arch = "wasm32"))]
    last: Option<std::time::Instant>,
}

/// The null engine's simulated plug-ins: the list a scan finds, and each plug-in the song puts
/// in a slot "loaded" (its status and parameters) as the song changes; windows opened are
/// counted. What the plug-in cards are tested on off Windows.
#[derive(Debug, Default)]
pub struct SimPlugins {
    pub installed: Vec<ripple_bridge::PluginClass>,
    /// What a loaded plug-in reports (its name is the song's).
    pub status: ripple_bridge::PluginStatus,
    pub params: Vec<ripple_bridge::PluginParam>,
    /// (lane, slot) → its name, as the song has it.
    pub loaded: std::collections::BTreeMap<(usize, i32), String>,
    /// Windows opened: (lane, slot, parent).
    pub windows: Vec<(usize, i32, isize)>,
    /// Scans run.
    pub scans: usize,
    /// The sandbox settings as last set (N7a: `plugin-sandbox`, `plugin-stable-in-app`,
    /// `pd-isolate`), and the reloads asked for (one slot, or all): a reload clears a crash.
    pub sandbox: Option<bool>,
    pub stable: Option<Vec<String>>,
    pub isolated: Option<bool>,
    pub reloads: Vec<Option<(usize, i32)>>,
    /// N7c: edits the plug-ins' windows made (tests push them; the next frame takes them).
    pub edits: Vec<ripple_bridge::PluginEdit>,
}

impl SimPlugins {
    /// Follows the song's plug-in slots (tracks' `plugins`).
    fn follow(&mut self, song: &Song) {
        self.loaded.clear();
        let tracks = song
            .room()
            .get("tracks")
            .and_then(|v| v.as_arr())
            .cloned()
            .unwrap_or_default();
        for t in tracks {
            let Some(lane) = t.get("lane").and_then(|v| v.as_f64()) else {
                continue;
            };
            for p in t
                .get("plugins")
                .and_then(|v| v.as_arr())
                .cloned()
                .unwrap_or_default()
            {
                let slot = p.get("slot").and_then(|v| v.as_f64()).unwrap_or(0.0) as i32;
                let name = p
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                self.loaded.insert((lane as usize, slot), name);
            }
        }
    }
}

impl NullBridge {
    /// Moves the playhead on by `seconds` while playing.
    pub fn advance(&mut self, seconds: f64) {
        if self.transport.playing && seconds.is_finite() && seconds > 0.0 {
            self.transport.position += seconds * RATE;
        }
    }
}

impl EngineBridge for NullBridge {
    fn midi_ports(&mut self) -> ripple_bridge::MidiPorts {
        ripple_bridge::MidiPorts {
            inputs: self.midi_inputs.clone(),
            off: self.midi_off.clone(),
            outputs: Vec::new(),
            error: self
                .midi_inputs
                .is_empty()
                .then(|| "no MIDI here".to_string()),
        }
    }
    fn set_midi_off(&mut self, off: Vec<String>) {
        self.midi_off = off;
    }
    fn open_song(&mut self, song: &Song) {
        if let Some(p) = &mut self.plugins {
            p.follow(song);
        }
        self.opened += 1;
        self.transport = Transport::default();
    }
    fn song_changed(&mut self, song: &Song, change: &SongChange) {
        if let Some(p) = &mut self.plugins {
            p.follow(song);
        }
        self.ops_seen += change.ops.len();
    }
    fn add_media(&mut self, _: &str, _: Audio) {}
    fn skipped(&self) -> Vec<String> {
        Vec::new()
    }
    fn play(&mut self) {
        self.transport.playing = true;
    }
    fn stop(&mut self) {
        self.transport.playing = false;
    }
    fn locate(&mut self, frame: u64) {
        self.transport.position = frame as f64;
    }
    fn preview_loop(&mut self, _: Option<(u64, u64)>) {}
    fn preview_tempo(&mut self, _: f64) {}
    fn end_preview(&mut self, _: &Song) {}
    fn preview(&mut self, audio: Option<Audio>, gain: f32) {
        self.previews.push(audio.map(|a| (a.frames(), gain)));
    }
    fn set_metronome(&mut self, on: bool) {
        self.metronome = on;
    }
    fn set_cue_out(&mut self, pair: u8) {
        self.cue_out = Some(pair);
    }
    fn set_count_in(&mut self, frames: u64) {
        self.count_in = frames;
    }
    fn transport(&self) -> Transport {
        self.transport
    }
    fn spectrum(&mut self) -> Option<Vec<f32>> {
        let k = self.reads as usize;
        let wobble = self.wobble;
        self.spectrum.as_ref().map(|b| {
            b.iter()
                .enumerate()
                .map(|(i, v)| {
                    if wobble {
                        v - ((k + i * 5) % 13) as f32
                    } else {
                        *v
                    }
                })
                .collect()
        })
    }
    fn device_spectrum(&mut self, _device: &str) -> Option<Vec<f32>> {
        self.spectrum()
    }
    fn meters(&mut self) -> Meters {
        if !self.wobble {
            return self.levels.clone();
        }
        self.reads += 1;
        let k = self.reads;
        let mut m = self.levels.clone();
        let w = |i: usize| (((k as usize + i * 7) % 23) as f32 / 23.0) * 0.9 + 0.05;
        for (i, x) in m.tracks.iter_mut().enumerate() {
            *x *= w(i);
        }
        for (i, x) in m.returns.iter_mut().enumerate() {
            *x *= w(i + 3);
        }
        m.master = [m.master[0] * w(1), m.master[1] * w(2)];
        for (i, x) in m.reductions.iter_mut().enumerate() {
            *x *= w(i + 5);
        }
        m.master_reductions = [m.master_reductions[0] * w(4), m.master_reductions[1] * w(6)];
        m
    }
    fn cpu(&mut self) -> Option<ripple_bridge::CpuLoads> {
        self.loads.clone()
    }
    fn live(&mut self, target: &LiveTarget, v: f64) -> bool {
        self.lives.push((target.clone(), v));
        true
    }
    fn end_live(&mut self, _: &Song, _: &LiveTarget) {}
    fn note(&mut self, lane: usize, pitch: u8, velocity: f32, _: bool) {
        self.notes.push((lane, pitch, velocity));
    }
    fn launch_slot(&mut self, lane: usize, scene: usize, at: u64) {
        self.launch_slot_from(lane, scene, at, None);
    }
    fn launch_slot_from(&mut self, lane: usize, scene: usize, at: u64, origin: Option<u64>) {
        let o = origin.map_or(String::new(), |o| format!(" from {o}"));
        self.session.push(format!("launch {lane} {scene} {at}{o}"));
    }
    fn launch_slot_as(
        &mut self,
        _: &Song,
        lane: usize,
        scene: usize,
        at: u64,
        origin: Option<u64>,
        gain: f64,
        take: Option<&str>,
    ) {
        let o = origin.map_or(String::new(), |o| format!(" from {o}"));
        let t = take.map_or(String::new(), |t| format!(" take {t}"));
        self.session
            .push(format!("launch {lane} {scene} {at}{o} x{gain:.3}{t}"));
    }
    fn stop_slot(&mut self, lane: usize, at: u64) {
        self.session.push(format!("stop {lane} {at}"));
    }
    fn repeat_slot(&mut self, lane: usize, scene: Option<usize>, _: [f64; 2]) {
        let s = scene.map_or("off".to_string(), |s| s.to_string());
        self.session.push(format!("repeat {lane} {s}"));
    }
    fn back_to_arrangement(&mut self) {
        self.session.push("arrangement".into());
    }
    fn audio_devices(&self) -> Vec<String> {
        Vec::new()
    }
    fn audio_setup(&self) -> Option<AudioSetup> {
        None
    }
    fn set_audio(&mut self, _: &AudioRequest) -> Result<Option<String>, String> {
        Err("the null engine plays nothing".into())
    }
    fn audio_route(&self) -> Option<String> {
        Some("No sound goes anywhere: there is no audio engine.".into())
    }
    fn restart_audio(&mut self) -> Result<(), String> {
        Err("the null engine plays nothing".into())
    }
    fn stop_all_sound(&mut self) {
        self.transport.playing = false;
    }
    fn arm(&mut self, lane: usize, input: Option<TrackInput>) {
        match input {
            Some(i) => {
                self.armed.insert(lane, i);
            }
            None => {
                self.armed.remove(&lane);
            }
        }
    }
    fn record(&mut self, on: bool) {
        self.transport.recording = on;
    }
    fn take_recordings(&mut self) -> Vec<Take> {
        if self.transport.recording {
            return Vec::new();
        }
        std::mem::take(&mut self.takes)
    }
    fn arm_notes(&mut self, lane: usize, on: bool) {
        if on {
            self.armed_notes.insert(lane);
        } else {
            self.armed_notes.remove(&lane);
        }
    }
    fn set_midi_targets(&mut self, lanes: &[usize]) {
        self.midi_targets = lanes.to_vec();
    }
    fn take_midi(&mut self) -> Vec<ripple_bridge::MidiIn> {
        std::mem::take(&mut self.midi_in)
    }
    unsafe fn open_plugin_window(
        &mut self,
        lane: usize,
        slot: i32,
        parent: WindowParent,
    ) -> Result<PluginWindow, String> {
        let Some(p) = &mut self.plugins else {
            return Err("the null engine has no plug-ins".into());
        };
        let Some(name) = p.loaded.get(&(lane, slot)).cloned() else {
            return Err("no plug-in there".into());
        };
        if !p.status.editor {
            return Err(format!("{name} has no window"));
        }
        p.windows.push((lane, slot, parent.0));
        Ok(PluginWindow {
            name,
            size: (400, 300),
            handle: Some(Box::new(())),
        })
    }
    fn plugin_list(&mut self) -> Vec<ripple_bridge::PluginClass> {
        self.plugins.as_mut().map_or(Vec::new(), |p| {
            p.scans += 1;
            p.installed.clone()
        })
    }
    fn plugin_status(&self, lane: usize, slot: i32) -> Option<ripple_bridge::PluginStatus> {
        let p = self.plugins.as_ref()?;
        let name = p.loaded.get(&(lane, slot))?;
        Some(ripple_bridge::PluginStatus {
            name: name.clone(),
            ..p.status.clone()
        })
    }
    fn take_plugin_edits(&mut self) -> Vec<ripple_bridge::PluginEdit> {
        self.plugins
            .as_mut()
            .map_or(Vec::new(), |p| std::mem::take(&mut p.edits))
    }
    fn plugin_params(&mut self, lane: usize, slot: i32) -> Vec<ripple_bridge::PluginParam> {
        match &self.plugins {
            Some(p) if p.loaded.contains_key(&(lane, slot)) => p.params.clone(),
            _ => Vec::new(),
        }
    }
    fn plugin_state(&mut self, lane: usize, slot: i32) -> Option<Vec<u8>> {
        let p = self.plugins.as_ref()?;
        p.loaded
            .contains_key(&(lane, slot))
            .then(|| b"RV3S-sim".to_vec())
    }
    fn set_plugin_sandbox(&mut self, on: bool) {
        if let Some(p) = &mut self.plugins {
            p.sandbox = Some(on);
        }
    }
    fn set_stable_plugins(&mut self, ids: Option<Vec<String>>) {
        if let Some(p) = &mut self.plugins {
            p.stable = ids;
        }
    }
    fn reload_plugins(&mut self, song: &Song, which: Option<(usize, i32)>) {
        if let Some(p) = &mut self.plugins {
            p.follow(song);
            p.reloads.push(which);
            p.status.crashed = false;
        }
    }
    fn set_patch_isolation(&mut self, on: bool) -> Vec<String> {
        if let Some(p) = &mut self.plugins {
            p.isolated = Some(on);
        }
        Vec::new()
    }
    fn render(&mut self, _: &Song, _: &RenderRequest) -> Result<Rendered, String> {
        Err("the null engine renders nothing".into())
    }
    fn take_controls(&mut self) -> Vec<ripple_bridge::ControlMsg> {
        std::mem::take(&mut self.sim.controls)
    }
    fn set_mapped(&mut self, list: &[ripple_bridge::Mapped]) {
        self.sim.mapped = list.to_vec();
    }
    fn midi_out(&mut self, device: &str, data: &[u8]) {
        self.sim.sent.push((device.to_string(), data.to_vec()));
    }
    fn set_sync(&mut self, s: &ripple_bridge::SyncSettings) {
        self.sim.set(s);
    }
    fn link_tempo(&mut self, bpm: f64) {
        self.sim.tempos.push(bpm);
    }
    fn sync_status(&self) -> Option<ripple_bridge::SyncState> {
        self.sim.status()
    }
    fn take_link_events(&mut self) -> Vec<ripple_bridge::LinkEvent> {
        std::mem::take(&mut self.sim.events)
    }
    /// The playhead moves with the wall clock (a frame at 60 Hz a poll in the browser).
    fn poll(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let now = std::time::Instant::now();
            let dt = self.last.map_or(0.0, |l| (now - l).as_secs_f64());
            self.last = Some(now);
            self.advance(dt);
        }
        #[cfg(target_arch = "wasm32")]
        self.advance(1.0 / 60.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_null_bridge_keeps_time_only_while_playing() {
        let mut b = NullBridge::default();
        b.advance(1.0);
        assert_eq!(b.transport().position, 0.0);
        b.play();
        b.advance(0.5);
        b.advance(0.25);
        assert!(b.transport().playing);
        assert_eq!(b.transport().position, 0.75 * RATE);
        b.stop();
        b.advance(1.0);
        b.locate(0);
        assert_eq!(b.transport(), Transport::default());
        let any: Box<dyn Bridge> = Box::new(b);
        assert!(any.as_any().is::<NullBridge>());
        assert_eq!(describe(any.as_ref()), "No audio (null engine)");
    }

    #[test]
    fn the_in_use_line_says_what_plays() {
        let s = AudioSetup {
            device: "Focusrite USB ASIO".into(),
            buffer: 128,
            in_ms: Some(4.2),
            out_ms: Some(5.5),
            outputs: 2,
            late: 0,
        };
        assert_eq!(
            in_use_line(Some(&s), None),
            "In use: Focusrite USB ASIO, 128 frames (2.7 ms) at 48 kHz, 5.5 ms out."
        );
        let late = AudioSetup { late: 3, ..s };
        assert!(in_use_line(Some(&late), None).ends_with(" 3 late blocks so far."));
        assert!(in_use_line(None, None).starts_with("No audio interface is open."));
        assert_eq!(
            in_use_line(None, Some(None)),
            "In use: the system output at 48 kHz, once the sound starts."
        );
        assert!(in_use_line(None, Some(Some(12.4))).contains("about 12 ms out"));
    }
}
