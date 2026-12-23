//! Which tracks an export renders, and the render matrix (N7d), as the page's
//! (`app/web/lite/stems.js` stemList, `exporter.js` matrixSources and runMatrix, lite.js
//! matrixRanges and renderMatrixOf):
//!
//! - [`stem_list`]: what a "Rendered track" choice exports: every track with clips or Session
//!   slots, every group with tracks in it and every return something sends to ("All individual
//!   tracks"), the selected tracks, or one track, group or return;
//! - [`matrix_ranges`]: the ranges the matrix renders (the song, the loop, the time selection,
//!   each section to the next);
//! - [`matrix_sources`]: the matrix's ticked tracks as files (the master first);
//! - [`Unique`]: every file of one export its own name.
//!
//! What was ticked is kept with the song (`setRenderMatrix`, no undo step).

use std::collections::BTreeSet;

use crate::automation::RETURN_LANE;
use crate::mixer::model::{Kind, Model};

/// A stem: its lane (a return's is `RETURN_LANE + r`) and its file's `{track}`.
#[derive(Clone, Debug, PartialEq)]
pub struct Stem {
    pub lane: usize,
    pub name: String,
}

/// stems.js stemList: which tracks a choice exports. `choice`: "master" (none), "all",
/// "selected" (`selected` lanes) or "track:<lane>"; `used`: the lanes with clips or slots.
pub fn stem_list(m: &Model, used: &BTreeSet<usize>, choice: &str, selected: &[usize]) -> Vec<Stem> {
    let track = |s: &crate::mixer::model::Strip| Stem {
        lane: s.lane,
        name: s.name.clone(),
    };
    let ret = |r: usize| {
        m.returns.get(r).map(|s| Stem {
            lane: RETURN_LANE + r,
            name: s.title(),
        })
    };
    if choice == "master" {
        return Vec::new();
    }
    if let Some(l) = choice.strip_prefix("track:") {
        let Ok(lane) = l.parse::<usize>() else {
            return Vec::new();
        };
        if lane >= RETURN_LANE {
            return ret(lane - RETURN_LANE).into_iter().collect();
        }
        return m.tracks.get(lane).map(track).into_iter().collect();
    }
    if choice == "selected" {
        return m
            .tracks
            .iter()
            .filter(|t| selected.contains(&t.lane))
            .map(track)
            .collect();
    }
    // A group with tracks in it (each with clips, or a group itself).
    let has_tracks = |g: usize| {
        m.tracks
            .iter()
            .any(|t| t.output == Some(g) && (used.contains(&t.lane) || t.kind == Kind::Group))
    };
    let mut out: Vec<Stem> = m
        .tracks
        .iter()
        .filter(|t| {
            if t.kind == Kind::Group {
                has_tracks(t.lane)
            } else {
                used.contains(&t.lane)
            }
        })
        .map(track)
        .collect();
    for r in 0..m.returns.len() {
        if m.tracks
            .iter()
            .any(|t| !t.mute && t.sends.get(r).is_some_and(|v| *v > 0.0))
        {
            out.extend(ret(r));
        }
    }
    out
}

/// A range the matrix can render: its key (as kept with the song), name and seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct MatrixRange {
    pub key: String,
    pub name: String,
    pub start: f64,
    pub end: f64,
}

/// lite.js matrixRanges: the whole song (to `end`), the loop and the time selection when there
/// are ones, each section to the next (the last to the song's end); repeated names numbered.
pub fn matrix_ranges(
    sections: &[(String, f64, String)],
    end: f64,
    lp: Option<(f64, f64)>,
    selection: Option<(f64, f64)>,
) -> Vec<MatrixRange> {
    let r = |key: &str, name: &str, start: f64, end: f64| MatrixRange {
        key: key.into(),
        name: name.into(),
        start,
        end,
    };
    let mut out = vec![r("song", "Song", 0.0, end)];
    if let Some((a, b)) = lp.filter(|(a, b)| b > a) {
        out.push(r("loop", "Loop", a, b));
    }
    if let Some((a, b)) = selection.filter(|(a, b)| b > a) {
        out.push(r("selection", "Selection", a, b));
    }
    let mut seen: Vec<(String, usize)> = Vec::new();
    for (i, (id, t, name)) in sections.iter().enumerate() {
        let to = sections.get(i + 1).map_or(end, |s| s.1);
        if to <= *t {
            continue;
        }
        let base = match name.trim() {
            "" => "Section".to_string(),
            n => n.to_string(),
        };
        let n = match seen.iter_mut().find(|s| s.0 == base) {
            Some(s) => {
                s.1 += 1;
                s.1
            }
            None => {
                seen.push((base.clone(), 1));
                1
            }
        };
        let shown = if n > 1 { format!("{base} {n}") } else { base };
        out.push(r(&format!("section:{id}"), &shown, *t, to));
    }
    out
}

/// What the matrix's track column offers: (key, name): the master, every track as its own
/// file, each track, group and return.
pub fn matrix_choices(m: &Model) -> Vec<(String, String)> {
    let mut out = vec![
        ("master".to_string(), "Master".to_string()),
        ("stems".to_string(), "All individual tracks".to_string()),
    ];
    for t in &m.tracks {
        out.push((format!("track:{}", t.lane), t.name.clone()));
    }
    for (r, s) in m.returns.iter().enumerate() {
        out.push((format!("track:{}", RETURN_LANE + r), s.title()));
    }
    out
}

/// exporter.js matrixSources: whether the master is ticked, and the ticked tracks as stems
/// (each once).
pub fn matrix_sources(m: &Model, used: &BTreeSet<usize>, keys: &[String]) -> (bool, Vec<Stem>) {
    let mut list: Vec<Stem> = Vec::new();
    for k in keys {
        if k == "master" {
            continue;
        }
        let choice = if k == "stems" { "all" } else { k.as_str() };
        for s in stem_list(m, used, choice, &[]) {
            if !list.iter().any(|x| x.lane == s.lane) {
                list.push(s);
            }
        }
    }
    (keys.iter().any(|k| k == "master"), list)
}

/// The matrix's count line: "6 files: 2 ranges × 3 tracks", or what is missing.
pub fn matrix_count(ranges: usize, master: bool, stems: usize) -> String {
    let per = usize::from(master) + stems;
    let n = ranges * per;
    if n == 0 {
        return "Tick at least one range and one track".into();
    }
    let s = |k: usize| if k == 1 { "" } else { "s" };
    format!(
        "{n} file{}: {ranges} range{} × {per} track{}",
        s(n),
        s(ranges),
        s(per)
    )
}

/// exporter.js runMatrix's pattern: the range and the track join it where it leaves them out
/// and they would name files alike.
pub fn matrix_pattern(pattern: &str, ranges: usize, per: usize) -> String {
    let mut p = if pattern.trim().is_empty() {
        "{song} {range} {track}".to_string()
    } else {
        pattern.trim().to_string()
    };
    if ranges > 1 && !p.contains("{range}") {
        p.push_str(" {range}");
    }
    if per > 1 && !p.contains("{track}") && !p.contains("{n}") {
        p.push_str(" {track}");
    }
    p
}

/// File names of one export, each its own ("x.wav", then "x 2.wav").
#[derive(Default)]
pub struct Unique(Vec<String>);

impl Unique {
    pub fn name(&mut self, name: &str) -> String {
        let (stem, ext) = match name.rfind('.') {
            Some(i) => (&name[..i], &name[i..]),
            None => (name, ""),
        };
        let mut n = name.to_string();
        let mut k = 2;
        while self.0.contains(&n.to_lowercase()) {
            n = format!("{stem} {k}{ext}");
            k += 1;
        }
        self.0.push(n.to_lowercase());
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_the_song_loop_selection_and_sections() {
        let secs = vec![
            ("a".to_string(), 0.0, "Verse".to_string()),
            ("b".to_string(), 8.0, "Chorus".to_string()),
            ("c".to_string(), 16.0, "Verse".to_string()),
            ("d".to_string(), 30.0, "".to_string()),
        ];
        let r = matrix_ranges(&secs, 30.0, Some((2.0, 4.0)), None);
        let names: Vec<&str> = r.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["Song", "Loop", "Verse", "Chorus", "Verse 2"]);
        assert_eq!(r[4].key, "section:c");
        assert_eq!((r[4].start, r[4].end), (16.0, 30.0));
    }

    #[test]
    fn patterns_and_names_keep_files_apart() {
        assert_eq!(matrix_pattern("{song}", 2, 3), "{song} {range} {track}");
        assert_eq!(matrix_pattern("{n} {song}", 1, 3), "{n} {song}");
        assert_eq!(matrix_count(2, true, 2), "6 files: 2 ranges × 3 tracks");
        assert_eq!(
            matrix_count(0, true, 2),
            "Tick at least one range and one track"
        );
        let mut u = Unique::default();
        assert_eq!(u.name("S Song.wav"), "S Song.wav");
        assert_eq!(u.name("s song.wav"), "s song 2.wav");
    }
}
