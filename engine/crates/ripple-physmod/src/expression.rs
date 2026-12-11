//! From the written score to a performance's timing and levels, by general rules rather than
//! by hand. Players don't invent every note's loudness and length: they follow a handful of
//! principles that performance research has measured and written down as rules. These are
//! from the KTH rule system (Friberg, Bresin and Sundberg, "Overview of the KTH rule system for
//! musical performance", Advances in Cognitive Psychology 2006) and Todd's model of phrasing
//! ("The dynamics of dynamics", JASA 1992):
//!
//! - **Phrase arch**: each phrase speeds up and grows towards a point a little past its middle,
//!   then slows and softens to its end; louder goes with faster (Todd). Phrases nest (a
//!   four-bar phrase holds two two-bar ones), and each level adds its own arch.
//! - **High loud**: higher notes a little louder.
//! - **Duration contrast**: short notes a little shorter and softer, long ones a little longer
//!   and fuller.
//! - **Final ritardando**: the end of a piece (or a phrase, less so) slows like a runner
//!   stopping: tempo falls as `(1 + (w^q − 1) x)^(1/q)` over the last stretch (Friberg and
//!   Sundberg, "Does music performance allude to locomotion?", JASA 1999).
//!
//! The amounts are the rules' "k" values: small by default, chosen by ear for a slow cantabile.
//! Pure functions; [`perform`] allocates its output (it runs before playing, not in it).

/// A written note: its pitch (MIDI number), length in beats, and the score's own dynamic
/// shading on it (hairpins, a lean on an expressive note), as a share of the level: 0 for
/// none, 0.5 half again as loud, −0.3 softer. The rules play on top of the markings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Written {
    pub midi: f32,
    pub beats: f32,
    pub mark: f32,
}

/// One level of phrasing: the notes that start its phrases (the first must be 0), and how
/// much its arches weigh.
#[derive(Debug, Clone, Copy)]
pub struct Phrasing<'a> {
    pub starts: &'a [usize],
    pub weight: f32,
}

/// How strongly each rule plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// Beats per minute at the phrase's mean.
    pub bpm: f32,
    /// The level the arches move around, 0 to 1.
    pub level: f32,
    /// The phrase arch: level swing (share of `level`, top to bottom) and tempo swing (share).
    pub arch_level: f32,
    pub arch_tempo: f32,
    /// Where the arch peaks, a share of the phrase.
    pub peak: f32,
    /// Level per octave above the line's mean pitch, a share of `level`.
    pub high_loud: f32,
    /// Duration contrast, a share.
    pub contrast: f32,
    /// The final ritardando: the tempo it ends at (share), over how many beats, and its
    /// curvature `q`. Every phrase of the top level ends with `phrase_end` of that slowing.
    pub ritard: f32,
    pub ritard_beats: f32,
    pub ritard_q: f32,
    pub phrase_end: f32,
}

impl Style {
    /// A slow, singing line (Adagio).
    pub fn cantabile(bpm: f32) -> Self {
        Self {
            bpm,
            level: 0.5,
            arch_level: 0.5,
            arch_tempo: 0.12,
            peak: 0.6,
            high_loud: 0.25,
            contrast: 0.06,
            ritard: 0.6,
            ritard_beats: 2.5,
            ritard_q: 3.0,
            phrase_end: 0.5,
        }
    }
}

impl Style {
    /// A sung line: the rules turned up until the phrase breathes (a wide arch, the high notes
    /// carried, passing notes light), the tempo kept steadier than the level so the rhythm
    /// stays the written one.
    pub fn singing(bpm: f32) -> Self {
        Self {
            level: 0.45,
            arch_level: 1.1,
            arch_tempo: 0.07,
            high_loud: 0.45,
            contrast: 0.15,
            ritard: 0.7,
            ..Self::cantabile(bpm)
        }
    }
}

/// A note as performed: start and length, s, and level, 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Played {
    pub start: f32,
    pub len: f32,
    pub level: f32,
}

/// The phrase arch, 0 to 1, `u` of the way through a phrase that peaks at `peak`: a smooth
/// rise and a smooth fall, not to nothing at either end (a phrase starts and ends somewhere).
pub fn arch(u: f32, peak: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    let p = peak.clamp(0.05, 0.95);
    let x = if u < p {
        u / p
    } else {
        1.0 - (u - p) / (1.0 - p)
    };
    0.15 + 0.85 * (0.5 - 0.5 * (std::f32::consts::PI * x).cos())
}

/// The runner's slowing: the tempo share `x` of the way through a final ritardando that ends
/// at `w` with curvature `q`.
pub fn ritard(x: f32, w: f32, q: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    (1.0 + (w.powf(q) - 1.0) * x).max(1e-6).powf(1.0 / q)
}

/// Performs `score` with `style` and the phrasing `levels` (the first level is the top: its
/// phrases get the ritardando at their ends).
pub fn perform(score: &[Written], levels: &[Phrasing], style: &Style) -> Vec<Played> {
    if score.is_empty() {
        return Vec::new();
    }
    // Each note's place in beats.
    let mut at = Vec::with_capacity(score.len());
    let mut b = 0.0;
    for n in score {
        at.push(b);
        b += n.beats;
    }
    let total = b;
    let mean_midi = score.iter().map(|n| n.midi * n.beats).sum::<f32>() / total.max(1e-6);
    let mean_beats = total / score.len() as f32;
    // A level's phrase containing beat `x`: its start and end, beats.
    let span = |l: &Phrasing, i: usize| {
        let k = l.starts.iter().rposition(|&s| s <= i).unwrap_or(0);
        let a = at[l.starts[k]];
        let e = l.starts.get(k + 1).map_or(total, |&s| at[s]);
        (a, e)
    };
    let weights: f32 = levels.iter().map(|l| l.weight).sum::<f32>().max(1e-6);
    let mut out = Vec::with_capacity(score.len());
    let mut t = 0.0;
    for (i, n) in score.iter().enumerate() {
        let mid = at[i] + 0.5 * n.beats;
        // The arches, mixed by weight, centred on 0.
        let a = levels
            .iter()
            .map(|l| {
                let (s, e) = span(l, i);
                l.weight * (arch((mid - s) / (e - s).max(1e-6), style.peak) - 0.5)
            })
            .sum::<f32>()
            / weights;
        let contrast = (n.beats / mean_beats).ln().clamp(-1.5, 1.5);
        let mut level = style.level
            * (1.0 + style.arch_level * a)
            * (1.0 + style.high_loud * (n.midi - mean_midi) / 12.0)
            * (1.0 + style.contrast * contrast)
            * (1.0 + n.mark).max(0.05);
        level = level.clamp(0.02, 1.0);
        let mut tempo = 1.0 + style.arch_tempo * a;
        // The ritardando at the top level's phrase ends (in full at the last).
        if let Some(top) = levels.first() {
            let (_, e) = span(top, i);
            let into = mid - (e - style.ritard_beats);
            if into > 0.0 {
                let end = if e >= total { 1.0 } else { style.phrase_end };
                let slow = ritard(into / style.ritard_beats, style.ritard, style.ritard_q);
                tempo *= 1.0 - end * (1.0 - slow);
            }
        }
        // Lengths keep closer to the written ones than levels do.
        let len =
            n.beats * 60.0 / style.bpm / tempo.max(0.2) * (1.0 + 0.3 * style.contrast * contrast);
        out.push(Played {
            start: t,
            len,
            level,
        });
        t += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> Vec<Written> {
        (0..16)
            .map(|i| Written {
                midi: 60.0 + (i % 8) as f32,
                beats: if i % 4 == 3 { 2.0 } else { 0.5 },
                mark: 0.0,
            })
            .collect()
    }

    #[test]
    fn arch_peaks_where_asked() {
        assert!((arch(0.6, 0.6) - 1.0).abs() < 1e-6);
        assert!(arch(0.0, 0.6) < 0.2 && arch(1.0, 0.6) < 0.2);
        assert!(arch(0.3, 0.6) < arch(0.5, 0.6));
    }

    #[test]
    fn ritard_slows_to_its_end_tempo() {
        assert!((ritard(0.0, 0.6, 3.0) - 1.0).abs() < 1e-6);
        assert!((ritard(1.0, 0.6, 3.0) - 0.6).abs() < 1e-4);
        assert!(ritard(0.5, 0.6, 3.0) > ritard(0.9, 0.6, 3.0));
    }

    #[test]
    fn markings_shade_the_level() {
        let mut s = line();
        let style = Style::cantabile(60.0);
        let top = [Phrasing {
            starts: &[0],
            weight: 1.0,
        }];
        let plain = perform(&s, &top, &style);
        s[5].mark = 0.4;
        let leaned = perform(&s, &top, &style);
        assert!(leaned[5].level > 1.3 * plain[5].level);
        assert_eq!(leaned[4].level, plain[4].level);
    }

    #[test]
    fn performance_is_contiguous_and_arched() {
        let s = line();
        let style = Style::cantabile(60.0);
        let p = perform(
            &s,
            &[Phrasing {
                starts: &[0],
                weight: 1.0,
            }],
            &style,
        );
        for w in p.windows(2) {
            assert!((w[0].start + w[0].len - w[1].start).abs() < 1e-5);
        }
        // The middle is louder than the ends, and the last notes slow down.
        let lvl = |i: usize| p[i].level;
        assert!(lvl(9) > lvl(0) && lvl(9) > lvl(15), "{p:?}");
        let per_beat = |i: usize| p[i].len / s[i].beats;
        assert!(per_beat(15) > 1.3 * per_beat(8), "{p:?}");
    }
}
