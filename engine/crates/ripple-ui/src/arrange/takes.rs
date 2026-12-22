//! Take lanes under a track and comping (N7b; app.js takeLanes, startTakeSel, promoteTake,
//! stepTake, compSegment; timeline.js drawTakes). A track whose `takeLanes` is on shows each of
//! its loop recordings' takes in a lane of its own, [`t::TAKE_H`] tall, under the track: the
//! whole take dim, what the comp plays from it bright. A drag on a take lane selects a range of
//! that take, a click the stretch of the comp under it; Enter (`take-promote`) puts the range in
//! the comp, ↑ ↓ (`take-up`, `take-down`) let the take above or below play it (also on a comp's
//! segment selected in the main lane). The groups come from `ripple_song::takes`, every change
//! is ripple-song's `compRange`.

use std::collections::{BTreeMap, BTreeSet};

use egui::{pos2, CornerRadius, Painter, Rect, Stroke};
use ripple_song::json::Value;
use ripple_song::takes::{take_groups_of, CompRange, TakeGroup};
use ripple_song::Song;

use crate::tokens as t;

/// A range selected on a take lane (app.js ui.takeSel).
#[derive(Clone, Debug, PartialEq)]
pub struct TakeSel {
    pub lane: usize,
    pub group: String,
    /// The take's index in its group (its lane under the track).
    pub take: usize,
    pub from: f64,
    pub to: f64,
}

/// A press on a take lane being dragged: where it began.
#[derive(Clone, Debug, PartialEq)]
struct TakeDrag {
    lane: usize,
    group: String,
    take: usize,
    anchor: f64,
}

/// The take lanes as last read, and the take range selected.
#[derive(Clone, Debug, Default)]
pub struct Takes {
    seen: Option<u64>,
    /// Every take group of the song (by lane, then origin).
    pub groups: Vec<TakeGroup>,
    /// The tracks showing their take lanes: how many lanes each.
    pub shown: BTreeMap<usize, usize>,
    pub sel: Option<TakeSel>,
    drag: Option<TakeDrag>,
    /// The press under way began on a take lane.
    pub(crate) press: bool,
}

impl Takes {
    /// Reads the groups again when the song changed (`version`: the mirror's).
    pub fn refresh(&mut self, song: &Song, version: u64) {
        if self.seen == Some(version) {
            return;
        }
        self.seen = Some(version);
        self.groups = take_groups_of(song, None);
        let showing: BTreeSet<usize> = song
            .room()
            .get("tracks")
            .and_then(Value::as_arr)
            .map(|ts| {
                ts.iter()
                    .filter(|t| ripple_song::js::truthy(t.get("takeLanes")))
                    .filter_map(|t| t.get("lane").and_then(Value::as_f64))
                    .map(|l| l as usize)
                    .collect()
            })
            .unwrap_or_default();
        self.shown.clear();
        for g in &self.groups {
            if showing.contains(&g.lane) && !g.takes.is_empty() {
                let n = self.shown.entry(g.lane).or_insert(0);
                *n = (*n).max(g.takes.len());
            }
        }
        // app.js refresh: a selection on a take lane gone lets go.
        let keep = self.sel.as_ref().is_some_and(|s| {
            self.groups.iter().any(|g| {
                g.id == s.group && self.shown.contains_key(&g.lane) && s.take < g.takes.len()
            })
        });
        if !keep {
            self.sel = None;
        }
    }

    /// The points of take lanes under `lane`.
    pub fn height(&self, lane: usize) -> f32 {
        self.shown.get(&lane).copied().unwrap_or(0) as f32 * t::TAKE_H
    }

    /// The group `id`.
    pub fn group(&self, id: &str) -> Option<&TakeGroup> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// The groups of a lane showing its take lanes.
    pub fn of_lane(&self, lane: usize) -> impl Iterator<Item = &TakeGroup> + '_ {
        let on = self.shown.contains_key(&lane);
        self.groups.iter().filter(move |g| on && g.lane == lane)
    }

    /// app.js compSegment: the one selected clip, when it is a comp's segment on a track
    /// showing its take lanes.
    pub fn comp_segment(&self, clips: &BTreeSet<String>) -> Option<(&TakeGroup, &CompRange)> {
        if clips.len() != 1 {
            return None;
        }
        let id = clips.iter().next()?;
        self.groups
            .iter()
            .filter(|g| self.shown.contains_key(&g.lane))
            .find_map(|g| g.ranges.iter().find(|r| &r.src == id).map(|r| (g, r)))
    }

    /// Whether ↑ ↓ and Enter are the take lanes' (app.js take-* `when`).
    pub fn has_keys(&self, clips: &BTreeSet<String>) -> bool {
        self.sel.is_some() || self.comp_segment(clips).is_some()
    }

    /// app.js promoteTake: the command that puts the selected range in the comp.
    pub fn promote(&self) -> Option<Value> {
        let s = self.sel.as_ref()?;
        let g = self.group(&s.group)?;
        let take = g.takes.get(s.take)?;
        Some(comp_range(&g.id, &take.id, s.from, s.to))
    }

    /// app.js stepTake: the take above (`dir` -1) or below plays the selected range (a take
    /// lane's selection, or the selected comp segment's stretch). The command, if the take
    /// changed, and what to say.
    pub fn step(&mut self, dir: i32, clips: &BTreeSet<String>) -> Option<(Option<Value>, String)> {
        let s = match self.sel.clone() {
            Some(s) => s,
            None => {
                let (g, r) = self.comp_segment(clips)?;
                TakeSel {
                    lane: g.lane,
                    group: g.id.clone(),
                    take: g.index_of(&r.take).unwrap_or(0),
                    from: r.from,
                    to: r.to,
                }
            }
        };
        let g = self.group(&s.group)?.clone();
        if g.takes.is_empty() {
            return None;
        }
        let k = (s.take as i64 + dir as i64).clamp(0, g.takes.len() as i64 - 1) as usize;
        let picked = TakeSel {
            take: k,
            ..s.clone()
        };
        let whole = picked.to - picked.from >= g.length - 1e-3;
        self.sel = Some(picked);
        let cmd = (k != s.take).then(|| self.promote()).flatten();
        let say = format!(
            "{} plays {}",
            g.takes[k].name,
            if whole {
                "the whole loop"
            } else {
                "the selection"
            }
        );
        Some((cmd, say))
    }

    /// A press on take lane `take` of `lane` at time `t` (snapped: `snapped`): the group nearest
    /// (app.js startTakeSel). None: no take there.
    pub fn press(&mut self, lane: usize, take: usize, t: f64, snapped: f64) -> Option<()> {
        let dist = |g: &TakeGroup| {
            if t < g.origin {
                g.origin - t
            } else if t > g.origin + g.length {
                t - g.origin - g.length
            } else {
                0.0
            }
        };
        let g = self
            .of_lane(lane)
            .min_by(|a, b| dist(a).total_cmp(&dist(b)))
            .filter(|g| take < g.takes.len());
        let Some(g) = g else {
            self.sel = None;
            self.drag = None;
            return None;
        };
        let anchor = snapped.clamp(g.origin, g.origin + g.length);
        self.drag = Some(TakeDrag {
            lane,
            group: g.id.clone(),
            take,
            anchor,
        });
        Some(())
    }

    /// The drag goes on to time `t` (snapped).
    pub fn drag_to(&mut self, t: f64) {
        let Some(d) = &self.drag else { return };
        let Some(g) = self.group(&d.group) else {
            return;
        };
        let b = t.clamp(g.origin, g.origin + g.length);
        self.sel = Some(TakeSel {
            lane: d.lane,
            group: d.group.clone(),
            take: d.take,
            from: d.anchor.min(b),
            to: d.anchor.max(b),
        });
    }

    /// The drag let go: a range too short to hear is none.
    pub fn drag_end(&mut self) {
        self.drag = None;
        if self.sel.as_ref().is_some_and(|s| s.to - s.from < 0.005) {
            self.sel = None;
        }
    }

    /// A click at time `t` (as pressed): the stretch of the comp under it, on this take (the
    /// whole take in a gap).
    pub fn click(&mut self, t: f64) {
        let Some(d) = self.drag.take() else { return };
        let Some(g) = self.group(&d.group) else {
            return;
        };
        let r = g.ranges.iter().find(|c| t >= c.from && t < c.to);
        self.sel = Some(TakeSel {
            lane: d.lane,
            group: d.group.clone(),
            take: d.take,
            from: r.map_or(g.origin, |r| r.from),
            to: r.map_or(g.origin + g.length, |r| r.to),
        });
    }

    /// A take's head clicked: that whole take (app.js take-head pointerdown).
    pub fn pick_take(&mut self, lane: usize, take: usize) {
        let Some(g) = self.of_lane(lane).next() else {
            return;
        };
        if take < g.takes.len() {
            self.sel = Some(TakeSel {
                lane,
                group: g.id.clone(),
                take,
                from: g.origin,
                to: g.origin + g.length,
            });
        }
    }

    /// The first group of `lane` and its take names (the heads' names).
    pub fn names(&self, lane: usize) -> Vec<String> {
        let n = self.shown.get(&lane).copied().unwrap_or(0);
        let g = self.of_lane(lane).next();
        (0..n)
            .map(|k| {
                g.and_then(|g| g.takes.get(k))
                    .map_or_else(|| format!("Take {}", k + 1), |t| t.name.clone())
            })
            .collect()
    }
}

/// ripple-song's `compRange`: take `take` of `group` plays from..to.
pub fn comp_range(group: &str, take: &str, from: f64, to: f64) -> Value {
    super::obj(&[
        ("cmd", "compRange".into()),
        ("group", group.into()),
        ("take", take.into()),
        ("from", Value::Num(from)),
        ("to", Value::Num(to)),
    ])
}

/// The take lanes' ground in `area` (the rows under the track), `n` lanes.
pub fn paint_ground(p: &Painter, area: Rect, n: usize) {
    for k in 0..n {
        let top = area.min.y + k as f32 * t::TAKE_H;
        let r = Rect::from_min_max(pos2(area.min.x, top), pos2(area.max.x, top + t::TAKE_H));
        p.rect_filled(
            r,
            CornerRadius::ZERO,
            if k % 2 == 1 {
                t::TAKE_LANE_ALT
            } else {
                t::TAKE_LANE
            },
        );
        p.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, t::LANE_SEP));
    }
}

/// The selected range on its take lane (timeline.js drawTakes: a light box with a line round).
pub fn paint_sel(p: &Painter, top: f32, xa: f32, xb: f32, k: usize) {
    let r = Rect::from_min_max(
        pos2(xa, top + k as f32 * t::TAKE_H + 1.0),
        pos2(xb.max(xa + 1.0), top + (k + 1) as f32 * t::TAKE_H - 1.0),
    );
    p.rect_filled(r, CornerRadius::ZERO, t::TAKE_SEL);
    p.rect_stroke(
        r,
        CornerRadius::ZERO,
        Stroke::new(1.0, t::TAKE_SEL_LINE),
        egui::StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    fn song() -> Song {
        let mut s = Song::new_song("T", 1_765_000_000_000.0, 1);
        let cmd = r#"{"cmd":"addTakeGroup","lane":0,"at":1,"takes":[{"media":"m1","seconds":4},{"media":"m2","seconds":4},{"media":"m3","seconds":4}]}"#;
        s.apply(&parse(cmd).unwrap()).unwrap();
        s.apply(&parse(r#"{"cmd":"setTrack","lane":0,"changes":{"takeLanes":true}}"#).unwrap())
            .unwrap();
        s
    }

    fn id(tk: &Takes, k: usize) -> String {
        format!("\"take\":\"{}\"", tk.groups[0].takes[k].id)
    }

    #[test]
    fn a_drag_selects_a_range_and_enter_comps_it() {
        let s = song();
        let mut tk = Takes::default();
        tk.refresh(&s, 1);
        assert_eq!(tk.shown.get(&0), Some(&3));
        assert_eq!(tk.height(0), 3.0 * t::TAKE_H);
        assert_eq!(tk.names(0).len(), 3);
        tk.press(0, 1, 2.0, 2.0).unwrap();
        tk.drag_to(3.0);
        tk.drag_end();
        let sel = tk.sel.clone().unwrap();
        assert_eq!((sel.take, sel.from, sel.to), (1, 2.0, 3.0));
        let cmd = tk.promote().unwrap().to_json();
        assert!(
            cmd.contains("\"compRange\"") && cmd.contains(&id(&tk, 1)),
            "{cmd}"
        );
        // A drag beyond the takes stops at their end.
        tk.press(0, 2, 4.0, 4.0).unwrap();
        tk.drag_to(99.0);
        assert_eq!(tk.sel.as_ref().unwrap().to, 5.0);
        // Too short to hear: none.
        tk.press(0, 0, 2.0, 2.0).unwrap();
        tk.drag_to(2.001);
        tk.drag_end();
        assert!(tk.sel.is_none());
    }

    #[test]
    fn a_click_picks_the_comps_stretch_and_the_arrows_step_through_the_takes() {
        let mut s = song();
        let mut tk = Takes::default();
        tk.refresh(&s, 1);
        let g = tk.groups[0].clone();
        s.apply(&comp_range(&g.id, &g.takes[1].id, 2.0, 3.0))
            .unwrap();
        tk.refresh(&s, 2);
        tk.press(0, 0, 2.5, 2.5).unwrap();
        tk.click(2.5);
        let sel = tk.sel.clone().unwrap();
        assert_eq!((sel.take, sel.from, sel.to), (0, 2.0, 3.0));
        let clips = BTreeSet::new();
        let (cmd, say) = tk.step(1, &clips).unwrap();
        assert!(cmd.unwrap().to_json().contains(&id(&tk, 1)));
        assert_eq!(
            say,
            format!("{} plays the selection", tk.groups[0].takes[1].name)
        );
        // At the top: nothing to change.
        tk.sel.as_mut().unwrap().take = 0;
        let (cmd, _) = tk.step(-1, &clips).unwrap();
        assert!(cmd.is_none());
        // A comp segment selected in the main lane steps too.
        tk.sel = None;
        let seg = tk.groups[0].ranges[1].clone();
        let one: BTreeSet<String> = [seg.src.clone()].into();
        assert!(tk.has_keys(&one));
        let (cmd, _) = tk.step(1, &one).unwrap();
        assert!(cmd.unwrap().to_json().contains(&id(&tk, 2)));
        // Hidden take lanes: no keys.
        s.apply(&parse(r#"{"cmd":"setTrack","lane":0,"changes":{"takeLanes":false}}"#).unwrap())
            .unwrap();
        tk.refresh(&s, 3);
        assert!(tk.sel.is_none() && !tk.has_keys(&one));
        assert_eq!(tk.height(0), 0.0);
    }
}
