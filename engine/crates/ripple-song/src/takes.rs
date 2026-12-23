//! The take groups on the time scale (lite.js takeGroupsOf), as a query for a native UI
//! (N7b comping): each loop recording's takes, its segments in the main lane and the comp's
//! ranges. The comp itself is changed by `compRange` (cmd/clips.rs).

use crate::cmd::clips::clip_of;
use crate::js::{to_string, truthy};
use crate::json::{Obj, Value};
use crate::Song;

const EPS: f64 = 1e-6;

/// One take of a group.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub id: String,
    pub name: String,
    pub media: String,
    pub seconds: f64,
}

/// A stretch of the comp: from..to (s on the time scale) plays `take`, from segment `src`.
#[derive(Clone, Debug, PartialEq)]
pub struct CompRange {
    pub from: f64,
    pub to: f64,
    pub take: String,
    pub src: String,
}

/// A take group (lite.js takeGroupsOf's entries).
#[derive(Clone, Debug, PartialEq)]
pub struct TakeGroup {
    pub id: String,
    pub lane: usize,
    /// Where the takes start (s) and how long they are.
    pub origin: f64,
    pub length: f64,
    pub stretch: f64,
    pub takes: Vec<Take>,
    /// The segments' ids, by time.
    pub segments: Vec<String>,
    pub ranges: Vec<CompRange>,
}

impl TakeGroup {
    /// lite.js compTakeAt: the take a time on the main lane plays, or None in a gap.
    pub fn take_at(&self, t: f64) -> Option<&str> {
        self.ranges
            .iter()
            .find(|r| t >= r.from - EPS && t < r.to)
            .map(|r| r.take.as_str())
    }
    /// The index of take `id`.
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.takes.iter().position(|t| t.id == id)
    }
}

/// lite.js takeGroupsOf (on `lane` only, when given), by lane then origin.
pub fn take_groups_of(song: &Song, lane: Option<usize>) -> Vec<TakeGroup> {
    let room = song.room();
    let empty = Obj::new();
    let r = room.as_obj().unwrap_or(&empty);
    let rid = song.room_id();
    let mut by: Vec<(String, Vec<&Value>)> = Vec::new();
    for i in song.items() {
        let Some(g) = i.get("takeGroup").filter(|g| truthy(Some(g))) else {
            continue;
        };
        if i.get("room") != Some(&rid)
            || i.get("kind").and_then(Value::as_str) != Some("memo")
            || i.get("at").is_none_or(Value::is_null)
            || truthy(i.get("binned"))
        {
            continue;
        }
        let g = to_string(Some(g));
        match by.iter_mut().find(|(k, _)| *k == g) {
            Some((_, l)) => l.push(i),
            None => by.push((g, vec![i])),
        }
    }
    let mut out = Vec::new();
    for (id, items) in by {
        let rf = items
            .iter()
            .copied()
            .find(|i| to_string(i.get("id")) == id)
            .unwrap_or(items[0]);
        let Some(rc) = clip_of(rf, r) else { continue };
        let l = rc.lane as usize;
        if lane.is_some_and(|x| x != l) {
            continue;
        }
        let origin = rc.at - rc.offset;
        let mut segs: Vec<_> = items
            .iter()
            .filter_map(|i| clip_of(i, r))
            .filter(|c| c.lane == rc.lane && (c.at - c.offset - origin).abs() < 1e-4)
            .collect();
        segs.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.len.total_cmp(&b.len)));
        let ranges = segs
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let end = s.at + s.len;
                let from = match i.checked_sub(1).map(|p| &segs[p]) {
                    Some(p) if p.at + p.len > s.at + EPS => (s.at + p.at + p.len) / 2.0,
                    _ => s.at,
                };
                let to = match segs.get(i + 1) {
                    Some(n) if n.at < end - EPS => (n.at + end) / 2.0,
                    _ => end,
                };
                CompRange {
                    from,
                    to,
                    take: to_string(Some(&s.take)),
                    src: to_string(Some(&s.id)),
                }
            })
            .collect();
        let takes = rf
            .get("takes")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .map(|t| Take {
                        id: to_string(t.get("id")),
                        name: t
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        media: to_string(t.get("media")),
                        seconds: t.get("seconds").and_then(Value::as_f64).unwrap_or(0.0),
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(TakeGroup {
            id,
            lane: l,
            origin,
            length: rc.length,
            stretch: rc.stretch,
            takes,
            segments: segs.iter().map(|c| to_string(Some(&c.id))).collect(),
            ranges,
        });
    }
    out.sort_by(|a, b| a.lane.cmp(&b.lane).then(a.origin.total_cmp(&b.origin)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn a_comp_reads_as_the_page_reads_it() {
        let mut s = Song::new_song("T", 1_765_000_000_000.0, 1);
        s.apply(&parse(r#"{"cmd":"addTakeGroup","lane":2,"at":1,"takes":[{"media":"a","seconds":4},{"media":"b","seconds":4}]}"#).unwrap()).unwrap();
        let g = take_groups_of(&s, Some(2));
        assert_eq!(g.len(), 1);
        let g = &g[0];
        assert_eq!((g.origin, g.length, g.takes.len()), (1.0, 4.0, 2));
        // The last pass plays.
        assert_eq!(g.take_at(2.0), Some(g.takes[1].id.as_str()));
        let first = g.takes[0].id.clone();
        let c = format!(
            r#"{{"cmd":"compRange","group":"{}","take":"{first}","from":2,"to":3}}"#,
            g.id
        );
        s.apply(&parse(&c).unwrap()).unwrap();
        let g = &take_groups_of(&s, None)[0];
        assert_eq!(g.ranges.len(), 3);
        assert_eq!(g.take_at(2.5), Some(first.as_str()));
        assert_eq!(g.take_at(1.5), Some(g.takes[1].id.as_str()));
        assert!(take_groups_of(&s, Some(0)).is_empty());
    }
}
