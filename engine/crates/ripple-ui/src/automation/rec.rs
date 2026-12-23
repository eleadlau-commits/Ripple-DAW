//! Recording automation (the page's autorec.js), shared by every control that can write it:
//! the heads' knobs, the mixer's strips, the devices' knobs, plug-in parameters (their knobs on
//! the card and their own windows). With the Automation Arm on and the song recording, a moved
//! control writes its envelope; two write modes, as Live's:
//!
//! - Touch (the default): it writes while the control is held, then the envelope goes back to
//!   the line it had;
//! - Latch: once touched it keeps writing, holding its last value, until playback or
//!   recording stops, the Arm goes off or the loop comes round.
//!
//! Out of recording, moving an automated control overrides its envelope (greyed, not played)
//! until Re-enable Automation. Each pass is thinned (`env::write_pass`) and is one undo step
//! (`setAutomation`, "Record automation").

use super::env::{self, Point};
use super::{set_command, Auto, Pass};
use crate::arrange::{Action, LiveTarget};

/// The playhead went back this far: the loop came round (autorec.js LOOP_BACK_S).
pub const LOOP_BACK_S: f64 = 0.05;
/// A move with no let-go of its own ends after this pause (autorec.js HOLD_MS).
pub const HOLD_S: f64 = 0.4;
/// A held gesture nothing ended (a lost let-go) ends after this (autorec.js STALE_MS).
pub const STALE_S: f64 = 4.0;

/// A control being moved, as its view sees it this frame.
#[derive(Clone, Debug)]
pub struct Control<'a> {
    pub lane: usize,
    pub key: &'a str,
    /// Its envelope as stored.
    pub points: &'a [Point],
    /// Its value as shown before this move (the envelope's where the song plays, or as set).
    pub shown: f64,
    /// The playhead (s).
    pub playhead: f64,
    /// The song is recording (playing, not counting in).
    pub recording: bool,
    /// What the engine hears live as it moves (none: the source keeps its own value).
    pub target: Option<LiveTarget>,
    /// Its name in the status line ("Volume", "Synth Cutoff").
    pub name: &'a str,
}

/// What a move came to, for the control's view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Still held: show the value it was moved to.
    Held,
    /// Let go, its pass written as automation (the control's own value stays).
    Written,
    /// Let go in Latch mode: the pass goes on writing until the transport stops.
    Latched,
    /// Let go, nothing written: the view commits its own value as one step, then ends the
    /// live value.
    Commit,
}

impl Auto {
    fn pass_at(&self, lane: usize, key: &str) -> Option<usize> {
        self.passes
            .iter()
            .position(|p| p.lane == lane && p.key == key)
    }

    /// Whether `lane`'s `key` is being written (held or latched).
    pub fn writing(&self, lane: usize, key: &str) -> bool {
        self.pass_at(lane, key).is_some()
    }

    /// The last value a pass on `lane`'s `key` wrote (a latched control shows it).
    pub fn written_value(&self, lane: usize, key: &str) -> Option<f64> {
        let p = &self.passes[self.pass_at(lane, key)?];
        p.written.last().map(|w| w.1)
    }

    /// Whether any pass is latched (the frame keeps them going).
    pub fn latched_any(&self) -> bool {
        self.passes.iter().any(|p| p.latched)
    }

    /// A control moved to `u` (as the song keeps it), let go when `done`; `wall` the wall
    /// clock (s). Pushes what the engine and the song are told.
    pub fn turned(
        &mut self,
        c: &Control<'_>,
        u: f64,
        done: bool,
        wall: f64,
        out: &mut Vec<Action>,
    ) -> Outcome {
        self.moved(c, u, wall, None, out);
        if let Some(t) = &c.target {
            out.push(Action::Live(t.clone(), u));
        }
        if !done {
            return Outcome::Held;
        }
        self.let_go(c.lane, c.key, c.playhead, c.recording, out)
            .unwrap_or(Outcome::Commit)
    }

    /// A move of a control (`timed`: a source with no let-go, ended after that pause): written
    /// while recording with the Arm on, else an automated one is overridden.
    pub fn moved(
        &mut self,
        c: &Control<'_>,
        u: f64,
        wall: f64,
        timed: Option<f64>,
        out: &mut Vec<Action>,
    ) {
        let (lane, key) = (c.lane, c.key);
        if c.recording && self.armed {
            let mut i = self.pass_at(lane, key);
            // The loop came round: what was written so far is one pass, a new one begins.
            if let Some(k) = i.filter(|&k| c.playhead < self.passes[k].last - LOOP_BACK_S) {
                self.finish(k, c.playhead, false, out);
                i = None;
            }
            let i = match i {
                Some(i) => i,
                None => {
                    let overridden = self.overridden(lane, key);
                    if overridden {
                        // Written over: it plays again once the pass is in (autorec.js).
                        self.overrides.remove(&(lane, key.to_string()));
                    } else if !c.points.is_empty() {
                        // The envelope stops playing while the pass writes it.
                        out.push(Action::Override(lane, Some(key.into()), true));
                    }
                    self.passes.push(Pass {
                        lane,
                        key: key.to_string(),
                        before: c.shown,
                        t0: c.playhead,
                        written: Vec::new(),
                        base: c.points.to_vec(),
                        last: c.playhead,
                        latched: false,
                        target: c.target.clone(),
                        timed,
                        wall,
                    });
                    self.passes.len() - 1
                }
            };
            let p = &mut self.passes[i];
            p.latched = false;
            p.last = p.last.max(c.playhead);
            p.wall = wall;
            if timed.is_some() {
                p.timed = timed;
            }
            match p.written.last_mut() {
                Some(w) if (w.0 - c.playhead).abs() < 1e-4 => w.1 = u,
                _ => p.written.push((c.playhead, u)),
            }
        } else if !c.points.is_empty() && !self.overridden(lane, key) {
            // Moved by hand: its automation is overridden until Re-enable Automation.
            self.overrides.insert((lane, key.to_string()));
            out.push(Action::Override(lane, Some(key.into()), true));
            out.push(Action::Status(format!(
                "{} is automated: moving it overrides the automation (Re-enable Automation plays it again)",
                c.name
            )));
        }
    }

    /// The control on `lane`'s `key` was let go: its pass is written (Touch) or goes on
    /// writing (Latch, while recording). None: it had no pass.
    pub fn let_go(
        &mut self,
        lane: usize,
        key: &str,
        playhead: f64,
        recording: bool,
        out: &mut Vec<Action>,
    ) -> Option<Outcome> {
        let i = self.pass_at(lane, key)?;
        if self.latch && recording && self.armed {
            let p = &mut self.passes[i];
            p.latched = true;
            p.timed = None;
            return Some(Outcome::Latched);
        }
        self.finish(i, playhead, recording, out);
        Some(Outcome::Written)
    }

    /// Each frame: latched passes run on with the playhead and end when the loop comes round
    /// or writing stops; a source with no let-go is let go after its pause.
    pub fn tick(&mut self, recording: bool, playhead: f64, wall: f64, out: &mut Vec<Action>) {
        let writing = recording && self.armed;
        let mut i = self.passes.len();
        while i > 0 {
            i -= 1;
            let p = &self.passes[i];
            if p.latched {
                if !writing || playhead < p.last - LOOP_BACK_S {
                    self.finish(i, playhead, false, out);
                } else {
                    self.passes[i].last = playhead;
                }
            } else if let Some(pause) = p.timed {
                if !writing {
                    self.finish(i, playhead, false, out);
                } else if wall - p.wall > pause {
                    let (lane, key) = (p.lane, p.key.clone());
                    self.let_go(lane, &key, playhead, recording, out);
                }
            }
        }
    }

    /// Every pass written (the Arm went off, the mode went to Touch, the song stopped).
    pub fn finish_all(&mut self, playhead: f64, out: &mut Vec<Action>) {
        while !self.passes.is_empty() {
            self.finish(self.passes.len() - 1, playhead, false, out);
        }
    }

    /// Latch's passes written (the mode went to Touch).
    pub fn finish_latched(&mut self, playhead: f64, out: &mut Vec<Action>) {
        let mut i = self.passes.len();
        while i > 0 {
            i -= 1;
            if self.passes[i].latched {
                self.finish(i, playhead, false, out);
            }
        }
    }

    /// Pass `i` merged into its envelope as one undo step; the envelope plays again and the
    /// live value lets go. `on`: still recording, so the pass runs to the playhead.
    fn finish(&mut self, i: usize, playhead: f64, on: bool, out: &mut Vec<Action>) {
        let p = self.passes.remove(i);
        let t1 = if on && playhead >= p.last {
            playhead
        } else {
            p.last
        };
        let pts = env::write_pass(&p.base, &p.written, &p.key, p.t0, t1, Some(p.before));
        if pts != p.base {
            out.push(Action::Apply(set_command(
                p.lane,
                &p.key,
                &pts,
                "Record automation",
            )));
            // The lane shows what was written.
            self.set_key(p.lane, &p.key);
        }
        if !self.overridden(p.lane, &p.key) {
            out.push(Action::Override(p.lane, Some(p.key.clone()), false));
        }
        if let Some(t) = p.target {
            out.push(Action::EndLive(t));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctl<'a>(points: &'a [Point], t: f64) -> Control<'a> {
        Control {
            lane: 0,
            key: "pan",
            points,
            shown: 0.0,
            playhead: t,
            recording: true,
            target: Some(LiveTarget::Pan(0)),
            name: "Pan",
        }
    }

    fn applied(out: &[Action]) -> Vec<&ripple_song::Value> {
        out.iter()
            .filter_map(|a| match a {
                Action::Apply(v) => Some(v),
                _ => None,
            })
            .collect()
    }

    fn last_point(v: &ripple_song::Value) -> (f64, f64) {
        let pts = env::points_from(v.get("points"));
        let p = pts.last().unwrap();
        (p[0], p[1])
    }

    #[test]
    fn touch_writes_while_held_and_ends_at_the_let_go() {
        let mut a = Auto {
            armed: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        assert_eq!(
            a.turned(&ctl(&[], 1.0), 0.2, false, 0.0, &mut out),
            Outcome::Held
        );
        assert!(a.writing(0, "pan"));
        assert_eq!(
            a.turned(&ctl(&[], 2.0), 0.6, true, 0.1, &mut out),
            Outcome::Written
        );
        assert!(!a.writing(0, "pan"));
        let w = applied(&out);
        assert_eq!(w.len(), 1);
        assert_eq!(last_point(w[0]), (2.0, 0.6));
        assert!(matches!(out.last(), Some(Action::EndLive(_))));
        assert_eq!(a.key(0), "pan", "the lane shows what was written");
    }

    #[test]
    fn latch_holds_the_last_value_until_writing_stops() {
        let mut a = Auto {
            armed: true,
            latch: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        a.turned(&ctl(&[], 1.0), 0.2, false, 0.0, &mut out);
        assert_eq!(
            a.turned(&ctl(&[], 1.5), 0.5, true, 0.1, &mut out),
            Outcome::Latched
        );
        assert!(applied(&out).is_empty(), "nothing written yet");
        assert!(
            !out.iter().any(|x| matches!(x, Action::EndLive(_))),
            "still heard"
        );
        assert_eq!(a.written_value(0, "pan"), Some(0.5));
        // The playhead runs on: the pass follows it.
        a.tick(true, 3.0, 1.0, &mut out);
        a.tick(true, 4.0, 2.0, &mut out);
        assert!(applied(&out).is_empty());
        // Playback stops: written to where it got, holding 0.5.
        a.tick(false, 4.0, 3.0, &mut out);
        let w = applied(&out);
        assert_eq!(w.len(), 1);
        assert_eq!(last_point(w[0]), (4.0, 0.5));
        assert!(!a.writing(0, "pan"));
    }

    #[test]
    fn latch_ends_when_the_loop_comes_round_or_the_mode_goes_to_touch() {
        let mut a = Auto {
            armed: true,
            latch: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        a.turned(&ctl(&[], 1.0), 0.2, true, 0.0, &mut out);
        a.tick(true, 2.0, 0.1, &mut out);
        a.tick(true, 0.5, 0.2, &mut out);
        assert_eq!(applied(&out).len(), 1, "the loop came round");
        assert_eq!(last_point(applied(&out)[0]).0, 2.0);
        let mut out = Vec::new();
        a.turned(&ctl(&[], 1.0), 0.3, true, 0.0, &mut out);
        assert!(a.latched_any());
        a.latch = false;
        a.finish_latched(1.2, &mut out);
        assert_eq!(applied(&out).len(), 1);
        assert!(!a.latched_any());
    }

    #[test]
    fn a_source_with_no_let_go_ends_after_a_pause_and_an_automated_one_is_overridden() {
        let mut a = Auto {
            armed: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut c = ctl(&[], 1.0);
        c.target = None;
        a.moved(&c, 0.4, 10.0, Some(HOLD_S), &mut out);
        a.tick(true, 1.1, 10.2, &mut out);
        assert!(a.writing(0, "pan"));
        a.tick(true, 1.6, 10.7, &mut out);
        assert!(!a.writing(0, "pan"));
        assert_eq!(applied(&out).len(), 1);
        // Not recording: an automated control moved is overridden, once.
        let pts = [[0.0, -1.0, 0.0], [4.0, 1.0, 0.0]];
        let mut c = ctl(&pts, 1.0);
        c.recording = false;
        let mut out = Vec::new();
        assert_eq!(a.turned(&c, 0.1, true, 0.0, &mut out), Outcome::Commit);
        assert!(a.overridden(0, "pan"));
        assert!(out
            .iter()
            .any(|x| matches!(x, Action::Override(0, Some(k), true) if k == "pan")));
    }
}
