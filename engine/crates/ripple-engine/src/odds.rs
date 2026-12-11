//! A note's chance and velocity range (Live 12's note probability and velocity deviation).
//!
//! A note with a chance below one plays only some of the times it comes round; a note with a
//! velocity range plays at a velocity somewhere between its own and its own plus the range.
//! Both are rolled from a hash of where the note is placed and which note it is, so the note-on
//! and the note-off of one pass always agree (a skipped note sends neither), the same pass
//! rolls the same way however the blocks fall, and a looping clip rolls afresh each time round.
//!
//! The page sends them packed into the pitch number (so the note arrays keep four numbers):
//! `pitch + 128 * (lost + 101 * zigzag(range))`, where `lost` is 100 minus the chance in per
//! cent and `zigzag` folds -127..127 onto 0..254. A plain note's number is its pitch.

/// A note's chance (0..1) and velocity range (-1..1, as a share of full velocity).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Odds {
    pub chance: f32,
    pub range: f32,
}

impl Default for Odds {
    fn default() -> Self {
        Self::SURE
    }
}

impl Odds {
    /// Always plays, at its own velocity.
    pub const SURE: Odds = Odds {
        chance: 1.0,
        range: 0.0,
    };

    pub fn is_sure(&self) -> bool {
        self.chance >= 1.0 && self.range == 0.0
    }
}

/// The pitch and odds of a packed pitch number from the page.
pub fn unpack(packed: f64) -> (u8, Odds) {
    if !packed.is_finite() || packed < 128.0 {
        return (packed.clamp(0.0, 127.0) as u8, Odds::SURE);
    }
    let whole = packed as u64;
    let pitch = (whole % 128) as u8;
    let code = whole / 128;
    let lost = (code % 101) as f32;
    let zz = (code / 101).min(254) as i32;
    let range = if zz % 2 == 0 { zz / 2 } else { -(zz + 1) / 2 };
    (
        pitch,
        Odds {
            chance: 1.0 - lost / 100.0,
            range: range as f32 / 127.0,
        },
    )
}

/// The packed number for a pitch with a chance in per cent (0..100) and a velocity range
/// (-127..127): the page's packing, for tests and the desktop app's own notes.
pub fn pack(pitch: u8, chance_pct: u32, range: i32) -> f64 {
    let lost = 100 - chance_pct.min(100) as u64;
    let r = range.clamp(-127, 127);
    let zz = if r >= 0 { 2 * r } else { -2 * r - 1 } as u64;
    (pitch.min(127) as u64 + 128 * (lost + 101 * zz)) as f64
}

/// A well-mixed 32-bit number from where a note is placed (`place`, a frame) and which note it
/// is (`index`) and a stream (`salt`): SplitMix64's finaliser (Steele, Lea and Flood, "Fast
/// splittable pseudorandom number generators", OOPSLA 2014; public domain constants).
pub fn hash(place: u64, index: u64, salt: u64) -> u32 {
    let mut z = place
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(index.wrapping_mul(0xD1B5_4A32_D192_ED03))
        .wrapping_add(salt.wrapping_mul(0x94D0_49BB_1331_11EB));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as u32
}

/// 0..1 from a hash.
pub fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Whether the note plays this pass, and at what velocity (0..1). `None` when skipped.
pub fn roll(odds: Odds, velocity: f32, place: u64, index: u64) -> Option<f32> {
    if odds.chance < 1.0 && unit(hash(place, index, 1)) >= odds.chance {
        return None;
    }
    if odds.range == 0.0 {
        return Some(velocity);
    }
    let v = velocity + odds.range * unit(hash(place, index, 2));
    Some(v.clamp(1.0 / 127.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_goes_both_ways() {
        assert_eq!(unpack(60.0), (60, Odds::SURE));
        assert_eq!(unpack(pack(60, 100, 0)), (60, Odds::SURE));
        for (p, c, r) in [
            (0u8, 0u32, -127i32),
            (127, 50, 127),
            (64, 99, -1),
            (12, 1, 1),
        ] {
            let (pitch, o) = unpack(pack(p, c, r));
            assert_eq!(pitch, p);
            assert!((o.chance - c as f32 / 100.0).abs() < 1e-6);
            assert!((o.range * 127.0 - r as f32).abs() < 1e-4);
        }
        assert_eq!(unpack(f64::NAN).0, 0);
        assert_eq!(unpack(-3.0), (0, Odds::SURE));
    }

    #[test]
    fn chance_plays_about_that_share() {
        let o = Odds {
            chance: 0.25,
            range: 0.0,
        };
        let played = (0..10_000)
            .filter(|&k| roll(o, 0.5, k * 4800, 3).is_some())
            .count();
        assert!((2200..2800).contains(&played), "{played}");
        // The same place and note always roll the same way.
        assert_eq!(roll(o, 0.5, 1234, 5), roll(o, 0.5, 1234, 5));
        assert_eq!(roll(Odds::SURE, 0.5, 1, 1), Some(0.5));
    }

    #[test]
    fn velocity_range_stays_between() {
        let up = Odds {
            chance: 1.0,
            range: 0.25,
        };
        let down = Odds {
            chance: 1.0,
            range: -0.25,
        };
        for k in 0..1000 {
            let v = roll(up, 0.5, k, 0).unwrap();
            assert!((0.5..=0.75).contains(&v));
            let v = roll(down, 0.5, k, 0).unwrap();
            assert!((0.25..=0.5).contains(&v));
        }
        assert_eq!(roll(up, 1.0, 7, 0), Some(1.0));
    }

    #[test]
    fn sure_notes_are_sorted_the_same_either_way() {
        use crate::{Note, Notes};
        // Out of order, with ties (kept in the order given), dropped notes and odd pitches.
        let notes: Vec<Note> = (0..200u64)
            .map(|i| Note {
                start: (i * 7919) % 50 * 10,
                len: if i % 17 == 0 { 0 } else { 100 + i },
                pitch: if i % 23 == 0 { 200 } else { (i % 90) as u8 },
                velocity: i as f32 / 200.0,
            })
            .collect();
        let bits = |n: &Notes| -> Vec<(u64, u64, u8, u32)> {
            n.as_slice()
                .iter()
                .map(|x| (x.start, x.len, x.pitch, x.velocity.to_bits()))
                .collect()
        };
        let plain = Notes::with_odds(notes.clone(), Vec::new(), Vec::new());
        let sure = Notes::with_odds(notes.clone(), vec![Odds::SURE; 200], Vec::new());
        // Only a dropped note (length 0) has a chance: the pairs' way, all sure once dropped.
        let mut odds = vec![Odds::SURE; 200];
        odds[17] = Odds {
            chance: 0.5,
            range: 0.0,
        };
        let paired = Notes::with_odds(notes, odds, Vec::new());
        assert_eq!(bits(&plain), bits(&paired));
        assert_eq!(bits(&sure), bits(&paired));
        assert!(paired.odds.is_empty() && plain.odds.is_empty());
        assert!(plain
            .as_slice()
            .windows(2)
            .all(|w| w[0].start <= w[1].start));
    }

    #[test]
    fn a_skipped_note_sends_neither_on_nor_off_whatever_the_blocks() {
        use crate::{note_events_at, Note, NoteEvent, Notes};
        let notes: Vec<Note> = (0..64)
            .map(|i| Note {
                start: i * 100,
                len: 150,
                pitch: 60 + (i % 3) as u8,
                velocity: 0.5,
            })
            .collect();
        let half = Odds {
            chance: 0.5,
            range: 0.3,
        };
        let notes = Notes::with_odds(notes, vec![half; 64], Vec::new());
        // One pass in one block, and the same pass in blocks of 37 frames.
        let run = |step: u64| {
            let mut all = Vec::new();
            let mut from = 0;
            while from < 7000 {
                let mut ev: Vec<NoteEvent> = Vec::with_capacity(256);
                assert!(note_events_at(
                    &notes,
                    0,
                    7000,
                    0,
                    from,
                    from,
                    from + step,
                    &mut ev
                ));
                all.extend(ev.iter().map(|e| (e.at, e.on, e.pitch, e.velocity)));
                from += step;
            }
            all.sort_by_key(|a| (a.0, a.1));
            all
        };
        let whole = run(7000);
        assert_eq!(whole, run(37));
        let ons = whole.iter().filter(|e| e.1).count();
        let offs = whole.len() - ons;
        assert_eq!(ons, offs);
        assert!((16..=48).contains(&ons), "{ons}");
        assert!(whole.iter().all(|e| !e.1 || (0.5..=0.8).contains(&e.3)));
        // Placed elsewhere (the loop's next time round), it rolls afresh.
        let mut ev: Vec<NoteEvent> = Vec::with_capacity(256);
        note_events_at(&notes, 7000, 7000, 7000, 7000, 7000, 14000, &mut ev);
        let again: Vec<_> = ev.iter().filter(|e| e.on).map(|e| e.at).collect();
        let first: Vec<_> = whole.iter().filter(|e| e.1).map(|e| e.0).collect();
        assert_ne!(again, first);
    }
}
