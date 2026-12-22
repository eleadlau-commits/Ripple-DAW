//! Capture Automation (Live 13; the page's autocap.js): while the song plays and nothing
//! writes automation, every live move of an automatable control (a knob, a fader, a send, a
//! device's or a plug-in's parameter) is kept for the last few bars; Capture (Ctrl+Alt+A)
//! writes them as the tracks' automation in one undo step. Passes split where the time went
//! back (the loop came round) are written in the order they were played, as touch writing
//! writes them (`automation::env::write_pass`).

use ripple_bridge::LiveTarget;

/// The bars it can keep (`capture-automation-bars` steps through them).
pub const CAPTURE_BARS: [u32; 5] = [2, 4, 8, 16, 32];
/// The time went back this far (s): a new pass.
const LOOP_BACK: f64 = 0.05;
/// The buffer's hard cap (a controller sends ~100 moves a second).
const MAX_MOVES: usize = 50_000;

/// A move kept: the control (lane, automation key), its value, the timeline's second, a
/// steady clock's second.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub lane: usize,
    pub key: String,
    pub v: f64,
    pub t: f64,
    pub w: f64,
}

/// A pass: from `t0` to `t1`, its points.
#[derive(Clone, Debug, PartialEq)]
pub struct CapPass {
    pub t0: f64,
    pub t1: f64,
    pub pts: Vec<(f64, f64)>,
}

/// The lane and automation key a live move writes (lite.js's keys), or None (the
/// crossfader isn't automated per track).
pub fn key_of(target: &LiveTarget) -> Option<(usize, String)> {
    use crate::automation::MASTER_LANE;
    Some(match target {
        LiveTarget::Gain(l) => (*l, "gain".into()),
        LiveTarget::Pan(l) => (*l, "pan".into()),
        LiveTarget::Send { lane, send } => (
            *lane,
            format!("send{}", (b'A' + (*send as u8).min(7)) as char),
        ),
        LiveTarget::MasterGain => (MASTER_LANE, "gain".into()),
        LiveTarget::Plugin { lane, slot, id } => (*lane, format!("plug:{slot}:{id}")),
        LiveTarget::Device {
            lane,
            device,
            field,
        } => (*lane, crate::automation::env::dev_key(device, field)),
        LiveTarget::Crossfader => return None,
    })
}

/// autocap.js passesOf: a control's moves (in order) as runs whose time only goes forward.
pub fn passes_of(moves: &[&Move]) -> Vec<CapPass> {
    let mut out: Vec<CapPass> = Vec::new();
    for m in moves {
        let new = out.last().is_none_or(|c| m.t < c.t1 - LOOP_BACK);
        if new {
            out.push(CapPass {
                t0: m.t,
                t1: m.t,
                pts: Vec::new(),
            });
        }
        let Some(cur) = out.last_mut() else { continue };
        match cur.pts.last_mut() {
            Some(last) if (last.0 - m.t).abs() < 1e-4 => last.1 = m.v,
            last => {
                let t = last.map_or(m.t, |l| m.t.max(l.0));
                cur.pts.push((t, m.v));
            }
        }
        cur.t1 = cur.t1.max(m.t);
    }
    out
}

/// The moves kept.
#[derive(Clone, Debug)]
pub struct AutoCap {
    pub moves: Vec<Move>,
    /// How many bars it keeps.
    pub bars: u32,
}

impl Default for AutoCap {
    fn default() -> Self {
        AutoCap {
            moves: Vec::new(),
            bars: 8,
        }
    }
}

impl AutoCap {
    /// A live move (only while the song plays and nothing writes automation).
    pub fn record(&mut self, lane: usize, key: String, v: f64, t: f64, w: f64) {
        if !v.is_finite() {
            return;
        }
        self.moves.push(Move { lane, key, v, t, w });
        if self.moves.len() > MAX_MOVES * 5 / 4 {
            let n = self.moves.len() - MAX_MOVES;
            self.moves.drain(..n);
        }
    }

    /// Lets go of what is older than `window` seconds before `now` (the steady clock).
    pub fn prune(&mut self, now: f64, window: f64) {
        let from = now - window;
        let i = self
            .moves
            .iter()
            .position(|m| m.w >= from)
            .unwrap_or(self.moves.len());
        self.moves.drain(..i);
        if self.moves.len() > MAX_MOVES {
            let n = self.moves.len() - MAX_MOVES;
            self.moves.drain(..n);
        }
    }

    /// The next number of bars kept (2, 4, 8, 16, 32, then 2 again).
    pub fn next_bars(&mut self) -> u32 {
        let i = CAPTURE_BARS
            .iter()
            .position(|b| *b == self.bars)
            .unwrap_or(2);
        self.bars = CAPTURE_BARS[(i + 1) % CAPTURE_BARS.len()];
        self.bars
    }

    /// What was moved in the last bars, by control: (lane, key, passes). It empties.
    pub fn take(&mut self, now: f64, window: f64) -> Vec<(usize, String, Vec<CapPass>)> {
        self.prune(now, window);
        let moves = std::mem::take(&mut self.moves);
        let mut ids: Vec<(usize, String)> = Vec::new();
        for m in &moves {
            if !ids.iter().any(|(l, k)| *l == m.lane && *k == m.key) {
                ids.push((m.lane, m.key.clone()));
            }
        }
        ids.into_iter()
            .map(|(lane, key)| {
                let mine: Vec<&Move> = moves
                    .iter()
                    .filter(|m| m.lane == lane && m.key == key)
                    .collect();
                let p = passes_of(&mine);
                (lane, key, p)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_become_passes_split_where_the_loop_came_round() {
        let mut c = AutoCap::default();
        for (i, t) in [1.0, 1.5, 2.0, 0.5, 0.8].iter().enumerate() {
            c.record(0, "gain".into(), i as f64, *t, 100.0 + i as f64);
        }
        c.record(2, "pan".into(), 0.3, 1.0, 104.0);
        let got = c.take(105.0, 60.0);
        assert_eq!(got.len(), 2);
        let (lane, key, passes) = &got[0];
        assert_eq!((*lane, key.as_str()), (0, "gain"));
        assert_eq!(passes.len(), 2);
        assert_eq!(passes[0].pts, vec![(1.0, 0.0), (1.5, 1.0), (2.0, 2.0)]);
        assert_eq!((passes[1].t0, passes[1].t1), (0.5, 0.8));
        assert!(c.moves.is_empty());
    }

    #[test]
    fn old_moves_are_let_go_and_bars_step() {
        let mut c = AutoCap::default();
        c.record(0, "gain".into(), 1.0, 1.0, 0.0);
        c.record(0, "gain".into(), 1.0, 2.0, 50.0);
        c.prune(60.0, 20.0);
        assert_eq!(c.moves.len(), 1);
        assert_eq!(c.next_bars(), 16);
        c.bars = 32;
        assert_eq!(c.next_bars(), 2);
        assert_eq!(
            key_of(&LiveTarget::Send { lane: 3, send: 1 }),
            Some((3, "sendB".into()))
        );
        assert_eq!(key_of(&LiveTarget::Crossfader), None);
        assert_eq!(
            key_of(&LiveTarget::Plugin {
                lane: 1,
                slot: -1,
                id: 7
            }),
            Some((1, "plug:-1:7".into()))
        );
    }
}
