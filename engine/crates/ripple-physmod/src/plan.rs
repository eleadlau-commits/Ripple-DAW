//! Phrasing as a least-action problem. A player's curves (the finger's pitch, the loudness
//! the bow makes, the vibrato's depth) are not drawn note by note: they are the smoothest
//! movement that still lands where the music asks. That is a variational problem, as in
//! mechanics: each curve `y(t)` minimises
//!
//! ```text
//! J[y] = Σ w(t) (y − y*(t))²  +  λ Σ (y‴)²  +  e Σ (y − rest)²
//! ```
//!
//! — staying near the target `y*` where the target matters (`w` high in the middle of a note,
//! low across a change of note, zero in a rest), moving with as little jerk as possible
//! (minimum-jerk movement: Flash and Hogan, "The coordination of arm movements", J.
//! Neuroscience 1985), and spending little effort away from rest. The weights are the
//! style: a Romantic player lets the finger travel (portamento) and the dynamics swing; a
//! Baroque one moves cleanly between notes, shapes each note on its own and keeps vibrato as
//! an ornament. The weights can later be learnt from recordings.
//!
//! Discretised at [`DT`], `J` is a quadratic form with a banded matrix (the third difference
//! couples four neighbours), so the optimum is one banded Cholesky solve: exact, and fast
//! enough to re-plan a phrase on every edit. The hard limits (a bow's length, Schelleng's
//! window) are kept by the bowing arm that plays the plan ([`crate::bowing`]). Offline: it
//! allocates (the render tier plans before playing).

/// The planning grid, s.
pub const DT: f32 = 0.005;

/// The curve `y` minimising `Σ w (y − target)² + λ Σ (Δ³y)² + effort Σ (y − rest)²`, with
/// `λ = (tau / DT)⁶`: `tau` is the smoothing's time scale, s (how long a move takes).
pub fn least_action(target: &[f32], weight: &[f32], tau: f32, effort: f32, rest: f32) -> Vec<f32> {
    let n = target.len();
    if n < 4 {
        return target.to_vec();
    }
    let lambda = ((tau / DT) as f64).powi(6);
    // Banded symmetric matrix, lower band: a[i][d] = A[i][i − d], d = 0..=3.
    let mut a = vec![[0f64; 4]; n];
    let mut b = vec![0f64; n];
    for i in 0..n {
        let w = weight[i].max(0.0) as f64;
        a[i][0] += w + effort as f64 + 1e-9;
        b[i] += w * target[i] as f64 + effort as f64 * rest as f64;
    }
    // λ D3ᵀ D3, D3 rows (−1, 3, −3, 1) over i .. i + 3.
    const K: [f64; 4] = [-1.0, 3.0, -3.0, 1.0];
    for r in 0..n - 3 {
        for p in 0..4 {
            for q in 0..=p {
                a[r + p][p - q] += lambda * K[p] * K[q];
            }
        }
    }
    // Banded Cholesky, A = L Lᵀ, L stored in the same band.
    for i in 0..n {
        for d in (0..4).rev() {
            if d > i {
                continue;
            }
            let j = i - d;
            let mut s = a[i][d];
            for k in 1..4 {
                if d + k > 3 || k > j {
                    break;
                }
                s -= a[i][d + k] * a[j][k];
            }
            if d == 0 {
                a[i][0] = s.max(1e-30).sqrt();
            } else {
                a[i][d] = s / a[j][0];
            }
        }
    }
    // Forward, then back substitution.
    for i in 0..n {
        let mut s = b[i];
        for d in 1..4.min(i + 1) {
            s -= a[i][d] * b[i - d];
        }
        b[i] = s / a[i][0];
    }
    for i in (0..n).rev() {
        let mut s = b[i];
        for d in 1..4 {
            if i + d < n {
                s -= a[i + d][d] * b[i + d];
            }
        }
        b[i] = s / a[i][0];
    }
    b.iter().map(|&v| v as f32).collect()
}

/// A style: the weights of the action.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// The finger: its time scale, s, how much of each side of a note change its target lets
    /// go of, s, and how much more on an upward leap of a fourth or more (the shift heard as
    /// portamento).
    pub pitch_tau: f32,
    pub transition: f32,
    pub shift: f32,
    /// The dynamics: time scale, s; strength (share of the guide's dB swing kept); effort (how
    /// strongly they stay near the mean); and a swell on each note, dB at its middle (a
    /// Baroque note's own shape).
    pub level_tau: f32,
    pub level_strength: f32,
    pub level_effort: f32,
    pub bulge: f32,
    /// The vibrato: cents on long notes and on short ones, and its time scale, s.
    pub vibrato_long: f32,
    pub vibrato_short: f32,
    pub vibrato_tau: f32,
}

impl Style {
    /// Romantic: the finger travels on the leaps, the dynamics swing wide, the vibrato sings
    /// through the line.
    pub fn romantic() -> Self {
        Self {
            pitch_tau: 0.022,
            transition: 0.03,
            shift: 0.08,
            level_tau: 0.06,
            level_strength: 1.0,
            level_effort: 0.0,
            bulge: 0.0,
            vibrato_long: 19.0,
            vibrato_short: 11.0,
            vibrato_tau: 0.12,
        }
    }

    /// Baroque: clean changes of finger, narrower dynamics, every note shaped on its own (a
    /// small swell), the vibrato light, an ornament.
    pub fn baroque() -> Self {
        Self {
            pitch_tau: 0.008,
            transition: 0.008,
            shift: 0.0,
            level_tau: 0.025,
            level_strength: 0.5,
            level_effort: 0.3,
            bulge: 3.0,
            vibrato_long: 5.0,
            vibrato_short: 1.0,
            vibrato_tau: 0.05,
        }
    }
}

/// A note for the planner: pitch (MIDI, with any intonation in it), start and length, s,
/// whether the bow lifts after it (a rest: no target until the next note), and its fingering
/// ([`crate::fingering`]): the string, whether the hand shifted to reach it, and whether the
/// string is open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub midi: f32,
    pub start: f32,
    pub len: f32,
    pub lift: bool,
    pub string: usize,
    pub shift: bool,
    pub open: bool,
}

/// The planned curves on the [`DT`] grid: each string's stopped pitch (cents, MIDI × 100:
/// the finger moves on a string between the notes it plays there, silently while another
/// string sounds), loudness (dB about the phrase's mean) and vibrato depth (cents).
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub pitch: [Vec<f32>; 4],
    pub level: Vec<f32>,
    pub vibrato: Vec<f32>,
}

/// Reads a planned curve at `t`, s (linear between grid points).
pub fn read(curve: &[f32], t: f32) -> f32 {
    let x = (t / DT).max(0.0);
    let k = (x as usize).min(curve.len().saturating_sub(2));
    let u = (x - k as f32).min(1.0);
    curve[k] + (curve[k + 1] - curve[k]) * u
}

/// Plans `notes` (in order) over `seconds` with `style`, the dynamics following `guide(t)`
/// (dB about its mean: a voice, or the rules' levels).
pub fn plan(notes: &[Note], guide: impl Fn(f32) -> f32, style: &Style, seconds: f32) -> Plan {
    let n = (seconds / DT) as usize + 2;
    let mut pitch_t = [(); 4].map(|_| vec![0f32; n]);
    let mut pitch_w = [(); 4].map(|_| vec![0f32; n]);
    let mut level_t = vec![0f32; n];
    let mut level_w = vec![0f32; n];
    let mut vib_t = vec![0f32; n];
    let mut vib_w = vec![0f32; n];
    for (i, note) in notes.iter().enumerate() {
        let a = (note.start / DT) as usize;
        let b = (((note.start + note.len) / DT) as usize).min(n);
        // How far into the change on each side the finger is free: only between notes on
        // one string (another string's note starts on its own finger), longer for a shift.
        let joined = |p: &Note, q: &Note| !p.lift && p.string == q.string;
        let free = |q: &Note| style.transition + if q.shift { style.shift } else { 0.0 };
        let rise = match i.checked_sub(1).map(|j| &notes[j]) {
            Some(p) if joined(p, note) => free(note),
            _ => 0.0,
        };
        let fall = match notes.get(i + 1) {
            Some(m) if joined(note, m) => free(m),
            _ => 0.0,
        };
        for k in a..b {
            let t = k as f32 * DT - note.start;
            let u = t / note.len.max(DT);
            let edge_in = if rise > 0.0 {
                (t / rise).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let edge_out = if fall > 0.0 {
                ((note.len - t) / fall).clamp(0.0, 1.0)
            } else {
                1.0
            };
            pitch_t[note.string][k] = 100.0 * note.midi;
            pitch_w[note.string][k] = edge_in.min(edge_out).powi(2);
            let swell = style.bulge * (std::f32::consts::PI * u).sin().powi(2);
            level_t[k] = style.level_strength * guide(k as f32 * DT) + swell;
            level_w[k] = 1.0;
            vib_t[k] = if note.open {
                0.0
            } else if note.len > 0.6 {
                style.vibrato_long
            } else {
                style.vibrato_short
            };
            vib_w[k] = 1.0;
        }
    }
    Plan {
        pitch: [0, 1, 2, 3].map(|s| {
            // A string never played rests at its open pitch.
            let w = &pitch_w[s];
            if w.iter().all(|&v| v == 0.0) {
                vec![100.0 * crate::fingering::OPEN[s]; n]
            } else {
                least_action(&pitch_t[s], w, style.pitch_tau, 0.0, 0.0)
            }
        }),
        level: least_action(&level_t, &level_w, style.level_tau, style.level_effort, 0.0),
        vibrato: least_action(&vib_t, &vib_w, style.vibrato_tau, 0.0, 0.0)
            .into_iter()
            .map(|v| v.max(0.0))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_constant_target_is_kept() {
        let y = least_action(&[3.0; 200], &[1.0; 200], 0.05, 0.0, 0.0);
        assert!(y.iter().all(|v| (v - 3.0).abs() < 1e-3), "{y:?}");
    }

    #[test]
    fn a_step_becomes_a_smooth_move_of_about_tau() {
        let n = 400;
        let target: Vec<f32> = (0..n)
            .map(|k| if k < n / 2 { 0.0 } else { 100.0 })
            .collect();
        let mut w = vec![1.0f32; n];
        // The target lets go around the change, as at a note change.
        for (k, v) in w.iter_mut().enumerate() {
            let d = (k as f32 - n as f32 / 2.0).abs() * DT;
            *v = (d / 0.03).clamp(0.0, 1.0).powi(2);
        }
        let y = least_action(&target, &w, 0.02, 0.0, 0.0);
        // Lands on both sides, moves through the middle, no step larger than a few cents per
        // grid point, and overshoots little.
        assert!(y[20].abs() < 1.0 && (y[n - 20] - 100.0).abs() < 1.0);
        assert!((y[n / 2] - 50.0).abs() < 10.0, "{}", y[n / 2]);
        let step = y
            .windows(2)
            .map(|p| (p[1] - p[0]).abs())
            .fold(0f32, f32::max);
        assert!(step < 15.0, "{step}");
        let over = y.iter().fold(0f32, |m, &v| m.max(v - 100.0).max(-v));
        assert!(over < 8.0, "{over}");
    }

    #[test]
    fn a_rest_is_bridged_smoothly() {
        let mut target = vec![0.0f32; 300];
        let mut w = vec![1.0f32; 300];
        for k in 100..200 {
            w[k] = 0.0;
            target[k] = -80.0;
        }
        for t in target.iter_mut().skip(200) {
            *t = 10.0;
        }
        let y = least_action(&target, &w, 0.03, 0.0, 0.0);
        // Nothing pulls towards the rest's value: it moves from 0 to 10 without dipping.
        assert!(y[150] > -2.0 && y[150] < 12.0, "{}", y[150]);
    }

    #[test]
    fn effort_pulls_towards_rest() {
        let free = least_action(&[10.0; 100], &[1.0; 100], 0.02, 0.0, 0.0);
        let held = least_action(&[10.0; 100], &[1.0; 100], 0.02, 1.0, 0.0);
        assert!((free[50] - 10.0).abs() < 1e-3 && (held[50] - 5.0).abs() < 1e-3);
    }

    #[test]
    fn styles_differ_where_they_should() {
        let notes = [
            Note {
                midi: 72.0,
                start: 0.1,
                len: 0.5,
                lift: false,
                string: 2,
                shift: false,
                open: false,
            },
            Note {
                midi: 77.0,
                start: 0.6,
                len: 1.0,
                lift: true,
                string: 2,
                shift: true,
                open: false,
            },
        ];
        let r = plan(&notes, |_| 0.0, &Style::romantic(), 2.0);
        let b = plan(&notes, |_| 0.0, &Style::baroque(), 2.0);
        // 40 ms after the leap the Romantic finger is still on its way; the Baroque one there.
        let t = 0.64;
        assert!(read(&r.pitch[2], t) < 7650.0, "{}", read(&r.pitch[2], t));
        assert!(read(&b.pitch[2], t) > 7680.0, "{}", read(&b.pitch[2], t));
        assert!(read(&r.vibrato, 1.2) > 3.0 * read(&b.vibrato, 1.2));
    }
}
