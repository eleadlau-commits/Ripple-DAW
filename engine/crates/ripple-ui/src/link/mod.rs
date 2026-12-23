//! Sync (N6 surfaces), as the page's sync.js: Ableton Link (ripple-native's clean-room
//! link.rs) and MIDI clock out, through ripple-bridge's sync calls (`set_sync`, `link_tempo`,
//! `sync_status`, `take_link_events`).
//!
//! - The transport bar's **Link** button (the page's `#link-btn`): "Link" off, "Link 2" on with
//!   two other apps in the session; lit while on. Shown where the bridge has a sync side (the
//!   desktop), as the page shows it in the desktop app only.
//! - Commands: `link` (on or off), `link-follow-only`, `midi-clock-out` (clock, with song
//!   position, to every MIDI output).
//! - Settings' Sync section ([`rows`]): the Link quantum (1, 2, 4, 8 beats), Start Stop Sync,
//!   Arrangement Sync (it includes Start Stop Sync, which then shows ticked and fixed), Follow
//!   Only, MIDI clock out and its sync delay (-500..500 ms). Kept on this computer as the page's
//!   `ripple.sync` (`Prefs` key `sync`), not with the song; Link itself starts off each time.
//! - Following: the session's tempo comes in as a quiet `setTempo` (never an undo step while
//!   it follows; one `endFollow` step when Link goes off, back from the tempo the song had); its
//!   starts and stops play and stop the transport; with Arrangement Sync a jump plays from the
//!   session's bar. The song's tempo goes out to the session whenever it changes. A song opened
//!   while others are in the session takes the session's tempo (Link's test plan, TEMPO-3); with
//!   Follow Only the song keeps the session's tempo whatever is edited, and Play waits.
//!
//! - N7e: MIDI clock in (`midi-clock-in`, [`clockin`]): the tempo, phase and transport follow
//!   the clock coming in on the desktop's MIDI inputs (the tempo quietly, as Link's; one
//!   `endFollow` step when following ends). Not kept between launches, as the page's.
//!
//! Not here (the page's, still to port): Link Audio and the Tempo Follower.

pub mod clockin;
pub mod sim;

pub use sim::SimSync;

use egui::{Role, Ui, WidgetInfo};
use ripple_bridge::{LinkEvent, SyncSettings, SyncState};
use ripple_song::json::{Obj, Value};

use crate::app::Workspace;
use crate::bridge::RATE;
use crate::tokens as t;

/// The commands this module runs.
pub const USABLE: [&str; 4] = [
    "link",
    "link-follow-only",
    "midi-clock-out",
    "midi-clock-in",
];
/// The quanta offered.
pub const QUANTA: [f64; 4] = [1.0, 2.0, 4.0, 8.0];
/// The Prefs key (the page's localStorage `ripple.sync`).
pub const PREFS: &str = "sync";
/// What Play says while the session leads (the page's FOLLOWING).
pub const FOLLOWING: &str =
    "Link Follow Only is on: the Link session starts and stops the transport";
pub const FOLLOW_NOTE: &str = "Follow Only: this app follows the Link session\u{2019}s tempo, and its starts and stops as the boxes above say, but never changes them; its tempo, Play and Record wait while it is on.";
pub const ARRANGE_NOTE: &str = "Arrangement Sync works between copies of Ripple Workspace (Live 13\u{2019}s format isn\u{2019}t published).";

/// sync.js syncSettings: the kept settings, made valid (`link` and `clock_out` aren't kept).
pub fn settings_of(v: Option<&Value>) -> SyncSettings {
    let o = v.and_then(Value::as_obj);
    let num = |k: &str| o.and_then(|o| o.get(k)).and_then(Value::as_f64);
    let flag = |k: &str| match o.and_then(|o| o.get(k)) {
        Some(Value::Bool(b)) => Some(*b),
        _ => None,
    };
    let d = num("clockDelay").filter(|d| d.is_finite()).unwrap_or(0.0);
    let q = num("quantum").filter(|q| QUANTA.contains(q)).unwrap_or(4.0);
    SyncSettings {
        link: false,
        quantum: q,
        start_stop: flag("startStop") != Some(false),
        arrange: flag("arrange") == Some(true),
        follow_only: flag("followOnly") == Some(true),
        clock_out: false,
        clock_delay_ms: ((d * 10.0).round() / 10.0).clamp(-500.0, 500.0),
    }
}

/// What is kept of the settings (sync.js save).
pub fn kept(s: &SyncSettings) -> Value {
    let mut o = Obj::new();
    o.insert("clockDelay", Value::Num(s.clock_delay_ms));
    o.insert("quantum", Value::Num(s.quantum));
    o.insert("arrange", Value::Bool(s.arrange));
    o.insert("startStop", Value::Bool(s.start_stop));
    o.insert("followOnly", Value::Bool(s.follow_only));
    Value::Obj(o)
}

/// The Link button's text (app.js frame): "Link", or "Link N" while on.
pub fn button_text(on: bool, peers: usize) -> String {
    if on {
        format!("Link {peers}")
    } else {
        "Link".into()
    }
}

/// What the `link` command says (app.js).
pub fn link_toast(s: &SyncSettings) -> String {
    if !s.link {
        return "Link off".into();
    }
    format!(
        "Link on: tempo, {}and the beat (a quantum of {}) shared with the apps on this network{}",
        if s.start_stop || s.arrange {
            "start/stop "
        } else {
            ""
        },
        s.quantum,
        if s.follow_only {
            ", following only"
        } else {
            ""
        }
    )
}

/// The sync's state in the Workspace.
#[derive(Debug, Default)]
pub struct Link {
    /// The settings as sent (`None` until read from the Prefs).
    pub settings: Option<SyncSettings>,
    /// What the sync side said this frame (None: there is none).
    pub state: Option<SyncState>,
    /// Following an outside tempo: the song's tempo when it began and the step's name.
    following: Option<(f64, String)>,
    /// The tempo last sent to the session, and the session's last heard.
    sent_bpm: Option<f64>,
    session_bpm: Option<f64>,
    /// The song the session's tempo was last taken for (TEMPO-3).
    room: Option<String>,
    /// Following MIDI clock (N7e): its follower while on.
    pub clock_in: Option<clockin::ClockIn>,
}

impl Link {
    /// The settings in use.
    pub fn now(&self) -> SyncSettings {
        self.settings.clone().unwrap_or_default()
    }
    /// Whether the session leads (Link on with Follow Only): Play waits.
    pub fn following(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|s| s.link && s.follow_only)
    }
    /// Whether Link is on.
    pub fn on(&self) -> bool {
        self.settings.as_ref().is_some_and(|s| s.link)
    }
}

/// What a Settings row changed.
fn row_toggle(ui: &mut Ui, name: &str, on: bool, enabled: bool) -> bool {
    let mut v = on;
    let r = ui.add_enabled(enabled, egui::Checkbox::new(&mut v, name));
    r.widget_info(|| {
        let mut i = WidgetInfo::labeled(Role::CheckBox, enabled, name);
        i.selected = Some(on);
        i
    });
    r.clicked() && enabled
}

/// Settings' Sync rows (sync.js mountSettings). The settings changed, if they were.
pub fn rows(ui: &mut Ui, s: &SyncSettings, state: &SyncState) -> Option<SyncSettings> {
    let mut out = s.clone();
    let mut changed = false;
    ui.horizontal(|ui| {
        let on = s.link;
        let r = crate::widgets::toggle(
            ui,
            "Ableton Link",
            &button_text(on, state.peers),
            on,
            t::ACCENT,
        );
        if r.clicked() {
            out.link = !on;
            changed = true;
        }
        ui.label(egui::RichText::new("Link quantum").color(t::MUTED));
        for q in QUANTA {
            let label = format!("{q} beat{}", if q == 1.0 { "" } else { "s" });
            let name = format!("Link quantum {label}");
            if crate::widgets::toggle(ui, &name, &format!("{q}"), s.quantum == q, t::ACCENT)
                .clicked()
                && s.quantum != q
            {
                out.quantum = q;
                changed = true;
            }
        }
    });
    if row_toggle(
        ui,
        "Link Start Stop Sync",
        s.start_stop || s.arrange,
        !s.arrange,
    ) {
        out.start_stop = !s.start_stop;
        changed = true;
    }
    if row_toggle(ui, "Link Arrangement Sync", s.arrange, true) {
        out.arrange = !s.arrange;
        changed = true;
    }
    if row_toggle(ui, "Link Follow Only", s.follow_only, true) {
        out.follow_only = !s.follow_only;
        changed = true;
    }
    for note in [FOLLOW_NOTE, ARRANGE_NOTE] {
        ui.label(egui::RichText::new(note).font(t::small()).color(t::QUIET));
    }
    if let Some(e) = &state.error {
        ui.label(
            egui::RichText::new(format!("Link couldn\u{2019}t run: {e}"))
                .font(t::small())
                .color(t::RECORD),
        );
    }
    ui.horizontal(|ui| {
        if row_toggle(ui, "Send MIDI clock", s.clock_out, true) {
            out.clock_out = !s.clock_out;
            changed = true;
        }
        let l = ui.label(egui::RichText::new("Sync delay").color(t::MUTED));
        let mut d = s.clock_delay_ms;
        let r = ui
            .add(
                egui::DragValue::new(&mut d)
                    .range(-500.0..=500.0)
                    .speed(0.5)
                    .suffix(" ms"),
            )
            .labelled_by(l.id);
        r.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::SpinButton, true, "MIDI clock out sync delay");
            i.value = Some(s.clock_delay_ms);
            i
        });
        if (d - s.clock_delay_ms).abs() > 1e-9 {
            out.clock_delay_ms = ((d * 10.0).round() / 10.0).clamp(-500.0, 500.0);
            changed = true;
        }
    });
    let outs = if state.outputs.is_empty() {
        "No MIDI outputs found.".to_string()
    } else {
        format!("MIDI outputs: {}", state.outputs.join(", "))
    };
    ui.label(egui::RichText::new(outs).font(t::small()).color(t::QUIET));
    ui.label(
        egui::RichText::new("Sync delay moves the clock sent to your MIDI gear later (positive) or earlier (negative), to line it up with what you hear. Link lines up the beat with the other apps\u{2019} at the quantum; Arrangement Sync also plays every Ripple in the session from the same bar when one starts or jumps.")
            .font(t::small())
            .color(t::QUIET),
    );
    changed.then_some(out)
}

impl Workspace {
    /// The settings, read from this computer's Prefs the first time.
    fn sync_settings(&mut self) -> SyncSettings {
        if self.link.settings.is_none() {
            self.link.settings = Some(settings_of(self.prefs.value(PREFS)));
        }
        self.link.now()
    }

    /// New sync settings: kept, sent, and (Link switched) the tempo handed over or followed
    /// back (sync.js setLink).
    pub fn set_sync(&mut self, s: SyncSettings) {
        let was = self.sync_settings();
        self.prefs.set(PREFS, Some(kept(&s)));
        if s.link && !was.link {
            let bpm = self.mirror.bpm();
            self.link.sent_bpm = Some(bpm);
            self.link.session_bpm = Some(bpm);
            self.link.room = self.room_id();
            self.bridge.link_tempo(bpm);
        }
        if !s.link && was.link && self.link.clock_in.is_none() {
            self.end_follow();
        }
        self.link.settings = Some(s.clone());
        self.bridge.set_sync(&s);
    }

    fn room_id(&self) -> Option<String> {
        self.song
            .room()
            .get("id")
            .and_then(Value::as_str)
            .map(String::from)
    }

    /// Runs this module's commands, and holds Play while the session leads. `Some` if it took
    /// the command.
    pub(crate) fn link_run(&mut self, id: &str) -> Option<bool> {
        match id {
            "play" if self.link.following() && !self.bridge.transport().playing => {
                self.status = FOLLOWING.into();
                Some(true)
            }
            "link" | "link-follow-only" | "midi-clock-out" => {
                if self.bridge.sync_status().is_none() {
                    self.status = if id == "midi-clock-out" {
                        "Sending MIDI clock needs the desktop app".into()
                    } else {
                        "Link needs the desktop app".into()
                    };
                    return Some(true);
                }
                let mut s = self.sync_settings();
                match id {
                    "link" => s.link = !s.link,
                    "link-follow-only" => s.follow_only = !s.follow_only,
                    _ => s.clock_out = !s.clock_out,
                }
                self.status = match id {
                    "link" => link_toast(&s),
                    "link-follow-only" if s.follow_only => {
                        "Link Follow Only: the session sets the tempo and the transport".into()
                    }
                    "link-follow-only" => "Link Follow Only off".into(),
                    _ if s.clock_out => {
                        "Sending MIDI clock, with song position, to every MIDI output".into()
                    }
                    _ => "MIDI clock off".into(),
                };
                self.set_sync(s);
                Some(true)
            }
            "midi-clock-in" => {
                if self.link.clock_in.take().is_some() {
                    if !self.link.on() {
                        self.end_follow();
                    }
                    self.status = "Not following MIDI clock".into();
                } else {
                    self.link.clock_in = Some(clockin::ClockIn::new(0.02, RATE));
                    self.status = "Following MIDI clock: the tempo, phase and transport follow the clock coming in".into();
                }
                Some(true)
            }
            _ => None,
        }
    }

    /// MIDI clock in (sync.js feed and createClockIn's callbacks): what the clock heard since
    /// the last frame asks of the transport.
    pub(crate) fn clock_frame(&mut self) {
        let heard = self.bridge.take_midi_clock();
        let Some(c) = self.link.clock_in.as_mut() else {
            return;
        };
        let mut acts = Vec::new();
        for m in heard {
            acts.extend(c.feed(&m.data, m.t, m.beat));
        }
        for a in acts {
            self.clock_act(a);
        }
    }

    /// One thing the clock asks.
    pub fn clock_act(&mut self, a: clockin::Act) {
        use clockin::Act;
        let playing = self.bridge.transport().playing;
        match a {
            Act::Tempo(bpm) => {
                self.follow_tempo(bpm, "Tempo (MIDI clock)");
            }
            Act::Start => {
                self.bridge.locate(0);
                if !playing {
                    self.run("play");
                }
            }
            Act::Continue => {
                if !playing {
                    self.run("play");
                }
            }
            Act::Stop => {
                if playing {
                    self.run("play");
                }
            }
            Act::Position(beat) => {
                if !playing {
                    let empty = Obj::new();
                    let room = self.song.room();
                    let tm = ripple_song::tempo::TempoMap::of_room(room.as_obj().unwrap_or(&empty));
                    let at = tm.time_at(beat).max(0.0);
                    self.bridge.locate((at * RATE).round() as u64);
                }
            }
            Act::Nudge(frames) => self.bridge.nudge_phase(frames),
        }
    }

    /// A tempo from outside (song.js followTempo): applied quietly, never an undo step while
    /// it follows. Whether the song now has it.
    pub fn follow_tempo(&mut self, bpm: f64, label: &str) -> bool {
        if !(bpm > 0.0 && bpm.is_finite()) {
            return false;
        }
        let tempo = ripple_song::time::tempo_of(self.song.room().get("tempo"));
        let was = tempo.get("bpm").and_then(Value::as_f64).unwrap_or(120.0);
        let points = tempo
            .get("points")
            .and_then(Value::as_arr)
            .is_some_and(|p| !p.is_empty());
        if (was - bpm).abs() < 0.005 && !points {
            self.record.tempo_held = None;
            return true;
        }
        // N7f: held while audio records, applied once it stops (song.js followHeld).
        if self.hold_tempo(bpm, label) {
            return false;
        }
        if self.link.following.is_none() {
            self.link.following = Some((was, label.to_string()));
        }
        let cmd = crate::app::cmd(&format!(
            r#"{{"cmd":"setTempo","changes":{{"bpm":{}}}}}"#,
            (bpm * 1000.0).round() / 1000.0
        ));
        let ok = self.song.apply_quiet(&cmd).is_ok();
        self.follow();
        ok
    }

    /// Following ended (song.js endFollow): one undo step back from the tempo the song had.
    pub fn end_follow(&mut self) -> bool {
        let Some((bpm, label)) = self.link.following.take() else {
            return false;
        };
        if (self.mirror.bpm() - bpm).abs() < 0.005 {
            return false;
        }
        self.song.begin_step(&label);
        let mut o = Obj::new();
        o.insert("cmd", Value::from("endFollow"));
        o.insert("bpm", Value::Num(bpm));
        o.insert("label", Value::from(label.as_str()));
        let _ = self.song.apply(&Value::Obj(o));
        self.song.end_step();
        self.follow();
        true
    }

    /// Every frame (sync.js frame and link): Link's news in, the song's tempo out.
    pub(crate) fn link_frame(&mut self) {
        self.clock_frame();
        self.link.state = self.bridge.sync_status();
        if self.link.state.is_none() {
            return;
        }
        let s = self.sync_settings();
        for e in self.bridge.take_link_events() {
            if !s.link {
                continue;
            }
            match e {
                LinkEvent::Tempo(bpm) => {
                    self.link.session_bpm = Some((bpm * 1000.0).round() / 1000.0);
                    if self.follow_tempo(bpm, "Tempo (Link)") {
                        self.link.sent_bpm = Some(self.mirror.bpm());
                    }
                }
                LinkEvent::Locate(beat) if s.arrange => {
                    let empty = Obj::new();
                    let room = self.song.room();
                    let tm = ripple_song::tempo::TempoMap::of_room(room.as_obj().unwrap_or(&empty));
                    let at = tm.time_at(beat).max(0.0);
                    self.bridge.locate((at * RATE).round() as u64);
                }
                LinkEvent::Locate(_) => {}
                LinkEvent::Playing(p) => {
                    if p != self.bridge.transport().playing {
                        if p {
                            self.bridge.play();
                        } else {
                            self.bridge.stop();
                        }
                    }
                }
            }
        }
        if s.link {
            let bpm = self.mirror.bpm();
            let room = self.room_id();
            let peers = self.link.state.as_ref().map_or(0, |st| st.peers);
            let opened = room != self.link.room && peers > 0;
            self.link.room = room;
            match self.link.session_bpm {
                Some(session) if (opened || s.follow_only) && session > 0.0 => {
                    if (bpm - session).abs() >= 0.0005 && self.follow_tempo(session, "Tempo (Link)")
                    {
                        self.link.sent_bpm = Some(self.mirror.bpm());
                    }
                }
                _ => {
                    if self.link.sent_bpm != Some(bpm) {
                        self.link.sent_bpm = Some(bpm);
                        self.link.session_bpm = Some(bpm);
                        self.bridge.link_tempo(bpm);
                    }
                }
            }
        }
    }

    /// The transport bar's Link button (where there is a sync side).
    pub(crate) fn link_button(&mut self, ui: &mut Ui) {
        let Some(state) = self.link.state.clone() else {
            return;
        };
        let on = self.link.on();
        let text = button_text(on, state.peers);
        let r = crate::widgets::toggle(ui, "Ableton Link", &text, on, t::ACCENT)
            .on_hover_text("Ableton Link: share tempo and start/stop with apps on this network");
        if r.clicked() {
            self.run("link");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    #[test]
    fn the_kept_settings_read_as_sync_js_reads_them() {
        let s = settings_of(None);
        assert_eq!(s.quantum, 4.0);
        assert!(s.start_stop && !s.arrange && !s.follow_only && !s.link);
        let v = parse(
            r#"{"clockDelay":-612,"quantum":3,"arrange":true,"startStop":false,"followOnly":true}"#,
        )
        .unwrap();
        let s = settings_of(Some(&v));
        assert_eq!(s.clock_delay_ms, -500.0);
        assert_eq!(s.quantum, 4.0, "3 isn't a quantum");
        assert!(s.arrange && !s.start_stop && s.follow_only);
        let back = settings_of(Some(&kept(&s)));
        assert_eq!(back, s);
    }

    #[test]
    fn the_button_and_the_toast_read_as_the_page() {
        assert_eq!(button_text(false, 3), "Link");
        assert_eq!(button_text(true, 2), "Link 2");
        let mut s = SyncSettings {
            link: true,
            ..Default::default()
        };
        assert_eq!(
            link_toast(&s),
            "Link on: tempo, start/stop and the beat (a quantum of 4) shared with the apps on this network"
        );
        s.start_stop = false;
        s.follow_only = true;
        assert!(link_toast(&s).ends_with("network, following only"));
        assert!(!link_toast(&s).contains("start/stop"));
        s.link = false;
        assert_eq!(link_toast(&s), "Link off");
    }
}
