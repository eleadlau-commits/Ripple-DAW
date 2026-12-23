//! What each track's session plays and what waits (session.js emptyState, request, tick,
//! stateFromView, arranger), by scene id. The engine's clock decides (follow actions, Repeat,
//! where a launch lands): its state ([`ripple_bridge::SlotState`], read every frame) is taken
//! once it has every launch the UI sent; until then, and on a bridge that can't tell (the null
//! engine), the requests take over here as the playhead reaches them.

use std::collections::{BTreeMap, HashMap};

use ripple_bridge::SlotState;

/// The clip a track plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Playing {
    pub scene: String,
    /// The frame its loop is counted from, and the frame it started on.
    pub base: f64,
    pub start: f64,
    /// Its loop, frames.
    pub len: f64,
    /// The time round its loop the engine said the playhead is in.
    pub loop_start: Option<f64>,
}

/// What waits on a track: a clip (or a stop: `scene` None) at frame `at`.
#[derive(Clone, Debug, PartialEq)]
pub struct Queued {
    pub scene: Option<String>,
    pub at: f64,
    pub len: f64,
    /// Legato: its loop counts from there.
    pub base: Option<f64>,
    /// A follow action or a repeat: not shown as waiting.
    pub auto: bool,
}

/// One track's session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lane {
    /// It has left the arrangement.
    pub active: bool,
    pub playing: Option<Playing>,
    pub queued: Option<Queued>,
}

/// What changed on a lane (for recording the session into the arrangement, and Gate).
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// A clip started at `at` (its loop from `base`).
    Started { scene: String, base: f64, at: f64 },
    /// Its clip stopped at `at`.
    Stopped { at: f64 },
}

/// Every track's session.
#[derive(Clone, Debug, Default)]
pub struct Play {
    pub lanes: BTreeMap<usize, Lane>,
    /// Launches sent per lane (the engine's state counts those it took).
    sent: HashMap<usize, u32>,
}

impl Play {
    pub fn get(&self, lane: usize) -> Option<&Lane> {
        self.lanes.get(&lane)
    }

    fn lane(&mut self, lane: usize) -> &mut Lane {
        self.lanes.entry(lane).or_default()
    }

    /// A launch (or a stop) sent to the engine for `lane`.
    pub fn sent(&mut self, lane: usize) {
        *self.sent.entry(lane).or_default() += 1;
    }

    /// Asks for a clip (or a stop) on frame `at`: one request waits per track.
    pub fn request(&mut self, lane: usize, q: Queued) {
        self.lane(lane).queued = Some(q);
    }

    /// A track left the arrangement without a clip (a stop while stopped).
    pub fn leave(&mut self, lane: usize) {
        self.lane(lane).active = true;
    }

    /// session.js tick: the playhead reached `pos`; requests due take over. The changes made.
    pub fn tick(&mut self, pos: f64) -> Vec<(usize, Change)> {
        let mut out = Vec::new();
        for (&lane, s) in self.lanes.iter_mut() {
            let Some(q) = s.queued.clone().filter(|q| pos >= q.at) else {
                continue;
            };
            s.queued = None;
            s.active = true;
            let was = s.playing.take();
            s.playing = q.scene.clone().map(|scene| Playing {
                scene,
                base: q.base.unwrap_or(q.at),
                start: q.at,
                len: q.len,
                loop_start: None,
            });
            match &s.playing {
                Some(p) => out.push((
                    lane,
                    Change::Started {
                        scene: p.scene.clone(),
                        base: p.base,
                        at: p.start,
                    },
                )),
                None if was.is_some() => out.push((lane, Change::Stopped { at: q.at })),
                None => {}
            }
        }
        out
    }

    /// session.js fromEngine/stateFromView: the engine's state of `lane`, its rows named by
    /// `ids` (the scenes top to bottom). Taken only once the engine has every launch sent.
    /// The change it made, if any.
    pub fn from_engine(
        &mut self,
        lane: usize,
        v: &SlotState,
        ids: &[String],
        pos: f64,
    ) -> Option<Change> {
        let n = self.sent.get(&lane).copied().unwrap_or(0);
        if v.launches > n {
            self.sent.insert(lane, v.launches); // it took more than this UI sent (a reload)
        } else if v.launches < n {
            return None; // our launch is on its way
        }
        let was = self.lanes.get(&lane).cloned().unwrap_or_default();
        let id = |row: Option<usize>, keep: Option<&String>| -> Option<String> {
            row.and_then(|r| ids.get(r).cloned())
                .or_else(|| keep.cloned())
        };
        let same = |p: &ripple_bridge::SlotPlaying| {
            was.playing
                .as_ref()
                .filter(|w| w.start == p.start as f64)
                .map(|w| &w.scene)
        };
        // A slot launched as a clip of its own (a launch's velocity, a take auditioned: N7f)
        // plays with no row in the engine: it is the one asked for.
        let asked = |p: &ripple_bridge::SlotPlaying| {
            same(p).or_else(|| {
                if p.scene.is_some() {
                    return None;
                }
                was.queued
                    .as_ref()
                    .filter(|q| (q.at - p.start as f64).abs() <= crate::bridge::RATE)
                    .and_then(|q| q.scene.as_ref())
                    .or_else(|| was.playing.as_ref().map(|w| &w.scene))
            })
        };
        let playing = v.playing.as_ref().and_then(|p| {
            Some(Playing {
                scene: id(p.scene, asked(p))?,
                base: p.base as f64,
                start: p.start as f64,
                len: p.loop_len as f64,
                loop_start: Some(p.loop_start as f64),
            })
        });
        let queued = v.next.as_ref().map(|q| Queued {
            scene: if q.stop {
                None
            } else {
                id(q.scene, was.queued.as_ref().and_then(|w| w.scene.as_ref()))
            },
            at: q.at as f64,
            len: was.queued.as_ref().map_or(0.0, |w| w.len),
            base: None,
            auto: q.auto,
        });
        let now = Lane {
            active: v.active,
            playing,
            queued,
        };
        let change = match (&was.playing, &now.playing) {
            (w, Some(p))
                if w.as_ref()
                    .is_none_or(|w| w.start != p.start || w.scene != p.scene) =>
            {
                Some(Change::Started {
                    scene: p.scene.clone(),
                    base: p.base,
                    at: p.start,
                })
            }
            (Some(_), None) => Some(Change::Stopped {
                at: was.queued.as_ref().map_or(pos, |q| q.at.min(pos)),
            }),
            _ => None,
        };
        if !now.active && now.playing.is_none() && now.queued.is_none() {
            self.lanes.remove(&lane);
        } else {
            self.lanes.insert(lane, now);
        }
        change
    }

    /// session.js stopAll: the transport stopped: playing clips stop (the tracks stay out of
    /// the arrangement). The lanes the engine must stop.
    pub fn stop_all(&mut self) -> Vec<usize> {
        let mut out = Vec::new();
        for (&lane, s) in self.lanes.iter_mut() {
            if s.playing.is_some() || (s.queued.is_some() && s.active) {
                out.push(lane);
                s.playing = None;
                s.queued = None;
                s.active = true;
            }
        }
        out
    }

    /// Back to the arrangement: every track.
    pub fn clear(&mut self) {
        self.lanes.clear();
    }

    /// Whether any track is out of the arrangement (Back to Arrangement lights).
    pub fn any_active(&self) -> bool {
        self.lanes
            .values()
            .any(|s| s.active || s.playing.is_some() || s.queued.is_some())
    }

    /// How many tracks play a clip.
    pub fn playing_count(&self) -> usize {
        self.lanes.values().filter(|s| s.playing.is_some()).count()
    }

    /// The lanes playing or waiting.
    pub fn busy(&self) -> Vec<usize> {
        self.lanes
            .iter()
            .filter(|(_, s)| s.playing.is_some() || s.queued.is_some())
            .map(|(l, _)| *l)
            .collect()
    }

    /// Whether `lane` plays the scene, or waits for it (not a follow action's).
    pub fn playing(&self, lane: usize, scene: &str) -> bool {
        self.get(lane)
            .and_then(|s| s.playing.as_ref())
            .is_some_and(|p| p.scene == scene)
    }
    pub fn queued(&self, lane: usize, scene: &str) -> bool {
        self.get(lane)
            .and_then(|s| s.queued.as_ref())
            .is_some_and(|q| !q.auto && q.scene.as_deref() == Some(scene))
    }
    /// A stop waits on `lane`.
    pub fn stopping(&self, lane: usize) -> bool {
        self.get(lane)
            .and_then(|s| s.queued.as_ref())
            .is_some_and(|q| q.scene.is_none())
    }
}

/// session.js arranger: what each track played, from which frame to which, while the session
/// is recorded into the arrangement.
#[derive(Clone, Debug, Default)]
pub struct Arranger {
    open: BTreeMap<usize, (String, f64, f64)>,
    /// The finished pieces: lane, scene id, its loop's base, from, to (frames).
    pub done: Vec<(usize, String, f64, f64, f64)>,
}

impl Arranger {
    /// A track's clip starts (or stops: None) at `at`.
    pub fn play(&mut self, lane: usize, seg: Option<(String, f64)>, at: f64) {
        self.close(lane, at);
        if let Some((scene, base)) = seg {
            self.open.insert(lane, (scene, base, at));
        }
    }
    fn close(&mut self, lane: usize, end: f64) {
        if let Some((scene, base, at)) = self.open.remove(&lane) {
            if end > at {
                self.done.push((lane, scene, base, at, end));
            }
        }
    }
    pub fn close_all(&mut self, end: f64) {
        let lanes: Vec<usize> = self.open.keys().copied().collect();
        for l in lanes {
            self.close(l, end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_bridge::{SlotNext, SlotPlaying};

    fn q(scene: Option<&str>, at: f64) -> Queued {
        Queued {
            scene: scene.map(String::from),
            at,
            len: 100.0,
            base: None,
            auto: false,
        }
    }

    #[test]
    fn requests_take_over_when_the_playhead_reaches_them() {
        let mut p = Play::default();
        p.request(2, q(Some("a"), 1000.0));
        assert!(p.queued(2, "a"));
        assert!(p.tick(999.0).is_empty());
        let ch = p.tick(1000.0);
        assert_eq!(
            ch,
            vec![(
                2,
                Change::Started {
                    scene: "a".into(),
                    base: 1000.0,
                    at: 1000.0
                }
            )]
        );
        assert!(p.playing(2, "a"));
        p.request(2, q(None, 2000.0));
        assert!(p.stopping(2));
        assert_eq!(p.tick(2000.0), vec![(2, Change::Stopped { at: 2000.0 })]);
        assert!(p.get(2).unwrap().active);
        assert!(p.any_active());
        assert!(p.busy().is_empty());
    }

    #[test]
    fn the_engine_is_followed_once_it_has_our_launches() {
        let ids: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        let mut p = Play::default();
        p.sent(0);
        p.request(0, q(Some("b"), 500.0));
        // A state from before our launch: not taken.
        let old = SlotState::default();
        assert_eq!(p.from_engine(0, &old, &ids, 0.0), None);
        assert!(p.queued(0, "b"));
        let v = SlotState {
            active: true,
            launches: 1,
            playing: Some(SlotPlaying {
                scene: Some(1),
                base: 500,
                start: 500,
                loop_start: 500,
                loop_len: 96000,
            }),
            next: Some(SlotNext {
                scene: Some(0),
                stop: false,
                at: 96500,
                auto: true,
                follow: true,
            }),
        };
        let ch = p.from_engine(0, &v, &ids, 600.0);
        assert!(matches!(ch, Some(Change::Started { ref scene, .. }) if scene == "b"));
        assert!(p.playing(0, "b"));
        // A follow action waits: not shown as waiting.
        assert!(!p.queued(0, "a"));
        assert_eq!(p.from_engine(0, &v, &ids, 700.0), None);
        // It stopped.
        let off = SlotState {
            active: true,
            launches: 1,
            ..Default::default()
        };
        assert!(matches!(
            p.from_engine(0, &off, &ids, 800.0),
            Some(Change::Stopped { .. })
        ));
    }

    #[test]
    fn stopping_the_transport_stops_clips_and_keeps_tracks_in_the_session() {
        let mut p = Play::default();
        p.request(1, q(Some("a"), 0.0));
        p.tick(0.0);
        assert_eq!(p.stop_all(), vec![1]);
        assert!(p.get(1).unwrap().active && p.get(1).unwrap().playing.is_none());
        p.clear();
        assert!(!p.any_active());
    }

    #[test]
    fn the_arranger_writes_down_what_played() {
        let mut a = Arranger::default();
        a.play(0, Some(("a".into(), 0.0)), 0.0);
        a.play(0, Some(("b".into(), 100.0)), 100.0);
        a.play(1, Some(("c".into(), 50.0)), 50.0);
        a.close_all(300.0);
        assert_eq!(a.done.len(), 3);
        assert_eq!(a.done[0], (0, "a".into(), 0.0, 0.0, 100.0));
        assert!(a.done.contains(&(0, "b".into(), 100.0, 100.0, 300.0)));
    }
}
