//! The left hand's choices: which string, which hand position and which finger play each
//! note. A violin is not a keyboard: the same note sounds different on different strings (a
//! G string's thick, dark tone against the A string's open one), a shift is heard as a slide
//! and a string crossing as a change of colour, and an open string rings but can't take
//! vibrato. Players choose fingerings that make a phrase easy and sound as they want it to.
//!
//! The choice is a shortest path (Viterbi) over the notes: every note's candidates are a
//! string and a hand position (where the first finger sits, in semitones above the open
//! string) that reach it, and the path's cost adds up shifts (more for longer ones, less in a
//! rest), string crossings, open strings, high positions and stretched fingers. A style
//! weighs them: a Romantic player stays on one string for its colour and shifts expressively;
//! a Baroque one keeps low positions, crosses strings freely and is happy with open strings.
//! The approach follows the fingering literature (Sayegh, "Fingering for string instruments
//! with the optimum path paradigm", Computer Music Journal 1989; Maezawa et al., "Violin
//! fingering estimation", ISMIR 2012); the costs are by ear.

/// A violin's open strings, MIDI: G3, D4, A4, E5.
pub const OPEN: [f32; 4] = [55.0, 62.0, 69.0, 76.0];
/// The highest hand position used, semitones above the open string.
pub const HIGHEST: i32 = 12;

/// One note's fingering: the string (0 = G … 3 = E), the hand position (semitones from the
/// open string to the first finger), the finger (0 = open, 1 to 4), and whether the hand
/// shifted to reach it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingering {
    pub string: usize,
    pub position: i32,
    pub finger: u8,
    pub shift: bool,
}

/// The costs of a style.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Costs {
    /// A shift, plus per semitone moved; shifts across a rest cost this share.
    pub shift: f32,
    pub shift_per: f32,
    pub shift_in_rest: f32,
    /// Crossing to a neighbouring string, per string crossed.
    pub cross: f32,
    /// An open string (no vibrato, a plainer tone).
    pub open: f32,
    /// Per semitone of hand position above first position.
    pub height: f32,
    /// A stretched finger (beyond the hand's span), per semitone.
    pub stretch: f32,
}

impl Costs {
    /// Romantic: colour of one string over ease; shifts welcome; open strings avoided.
    pub fn romantic() -> Self {
        Self {
            shift: 1.0,
            shift_per: 0.08,
            shift_in_rest: 0.3,
            cross: 3.0,
            open: 3.0,
            height: 0.02,
            stretch: 1.5,
        }
    }

    /// Baroque: low positions, crossings cheap, open strings welcome.
    pub fn baroque() -> Self {
        Self {
            shift: 3.0,
            shift_per: 0.3,
            shift_in_rest: 0.5,
            cross: 0.4,
            open: 0.0,
            height: 0.4,
            stretch: 1.5,
        }
    }
}

/// The finger for a note `offset` semitones above the open string with the hand at
/// `position`, and how far it stretches beyond the hand's span (`None` if it can't reach).
/// The first finger sits at the position and each further finger a whole tone or a semitone
/// higher: fingers reach `position − 1` (a first finger stretched back) to `position + 6`
/// (the fourth finger), and `+7` with a stretch.
pub fn finger(offset: i32, position: i32) -> Option<(u8, i32)> {
    if offset == 0 {
        return Some((0, 0));
    }
    let d = offset - position;
    match d {
        -1 => Some((1, 1)),
        0 | 1 => Some((1, 0)),
        2 | 3 => Some((2, 0)),
        4 => Some((3, 0)),
        5 | 6 => Some((4, 0)),
        7 => Some((4, 1)),
        _ => None,
    }
}

/// A note for the fingering: its pitch (MIDI) and whether a rest comes before it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub midi: f32,
    pub after_rest: bool,
}

/// The cheapest fingering for `notes` with `costs` (one per note). A note out of the
/// violin's range gets the nearest string's open fingering.
pub fn choose(notes: &[Note], costs: &Costs) -> Vec<Fingering> {
    // Candidates per note: (string, position, finger, stretch).
    let cands: Vec<Vec<(usize, i32, u8, i32)>> = notes
        .iter()
        .map(|n| {
            let mut c = Vec::new();
            for (s, &open) in OPEN.iter().enumerate() {
                let offset = (n.midi - open).round() as i32;
                if !(0..=HIGHEST + 7).contains(&offset) {
                    continue;
                }
                if offset == 0 {
                    // Open, or the fourth finger on the string below (handled there).
                    c.push((s, 1, 0, 0));
                    continue;
                }
                for p in 1..=HIGHEST {
                    if let Some((f, st)) = finger(offset, p) {
                        c.push((s, p, f, st));
                    }
                }
            }
            if c.is_empty() {
                c.push((0, 1, 0, 0));
            }
            c
        })
        .collect();
    let own = |n: &(usize, i32, u8, i32)| {
        let (_, p, f, st) = *n;
        (if f == 0 { costs.open } else { 0.0 })
            + costs.height * (p - 1).max(0) as f32
            + costs.stretch * st as f32
    };
    let link = |a: &(usize, i32, u8, i32), b: &(usize, i32, u8, i32), rest: bool| {
        let cross = costs.cross * (a.0 as f32 - b.0 as f32).abs();
        // An open string needs no hand: the hand stays where it was.
        let moved = if b.2 == 0 || a.2 == 0 {
            0
        } else {
            (a.1 - b.1).abs()
        };
        let shift = if moved > 0 {
            (costs.shift + costs.shift_per * moved as f32)
                * if rest { costs.shift_in_rest } else { 1.0 }
        } else {
            0.0
        };
        cross + shift
    };
    // Viterbi.
    let mut cost: Vec<f32> = cands[0].iter().map(own).collect();
    let mut back: Vec<Vec<usize>> = vec![Vec::new()];
    for i in 1..notes.len() {
        let mut next = Vec::with_capacity(cands[i].len());
        let mut from = Vec::with_capacity(cands[i].len());
        for b in &cands[i] {
            let (k, c) = cands[i - 1]
                .iter()
                .enumerate()
                .map(|(k, a)| (k, cost[k] + link(a, b, notes[i].after_rest)))
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .unwrap();
            next.push(c + own(b));
            from.push(k);
        }
        cost = next;
        back.push(from);
    }
    let mut k = (0..cost.len())
        .min_by(|&x, &y| cost[x].total_cmp(&cost[y]))
        .unwrap_or(0);
    let mut path = vec![0usize; notes.len()];
    for i in (0..notes.len()).rev() {
        path[i] = k;
        if i > 0 {
            k = back[i][k];
        }
    }
    let mut out: Vec<Fingering> = Vec::with_capacity(notes.len());
    for (i, &k) in path.iter().enumerate() {
        let (s, p, f, _) = cands[i][k];
        let shift = i > 0 && f != 0 && {
            // The last stopped note's position.
            let last = (0..i).rev().find(|&j| out[j].finger != 0);
            last.is_some_and(|j| out[j].position != p)
        };
        out.push(Fingering {
            string: s,
            position: p,
            finger: f,
            shift,
        });
    }
    out
}

/// A fingering written the way players mark it: string name, finger, and position.
pub fn describe(f: &Fingering) -> String {
    let string = ["G", "D", "A", "E"][f.string];
    if f.finger == 0 {
        format!("{string} open")
    } else {
        // Position number: first position has the first finger one or two semitones up.
        let pos = match f.position {
            ..=2 => 1,
            3 | 4 => 2,
            5 => 3,
            6 | 7 => 4,
            8 | 9 => 5,
            10 => 6,
            p => 6 + (p - 10) / 2,
        };
        format!("{string} {} (pos {pos})", f.finger)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(midis: &[f32]) -> Vec<Note> {
        midis
            .iter()
            .map(|&midi| Note {
                midi,
                after_rest: false,
            })
            .collect()
    }

    #[test]
    fn every_fingering_sounds_its_note() {
        let notes = line(&[55.0, 60.0, 62.0, 65.0, 69.0, 72.0, 76.0, 79.0, 84.0]);
        for costs in [Costs::romantic(), Costs::baroque()] {
            for (n, f) in notes.iter().zip(choose(&notes, &costs)) {
                let offset = (n.midi - OPEN[f.string]).round() as i32;
                let (fin, _) = finger(offset, f.position).unwrap();
                assert_eq!(fin, f.finger, "{n:?} {f:?}");
            }
        }
    }

    #[test]
    fn a_scale_in_first_position_crosses_strings_baroque() {
        // D major in first position: D string then A string, no shifts.
        let notes = line(&[62.0, 64.0, 66.0, 67.0, 69.0, 71.0, 73.0, 74.0]);
        let f = choose(&notes, &Costs::baroque());
        assert!(f.iter().all(|x| !x.shift), "{f:?}");
        assert!(f.iter().all(|x| x.position <= 2), "{f:?}");
    }

    #[test]
    fn romantic_stays_on_a_string_where_baroque_crosses() {
        let notes = line(&[67.0, 69.0, 71.0, 72.0, 74.0, 76.0]);
        let r = choose(&notes, &Costs::romantic());
        let b = choose(&notes, &Costs::baroque());
        let crossings =
            |f: &[Fingering]| f.windows(2).filter(|w| w[0].string != w[1].string).count();
        assert!(crossings(&r) < crossings(&b), "{r:?} {b:?}");
        assert!(r.iter().all(|x| x.finger != 0), "{r:?}");
    }
}
