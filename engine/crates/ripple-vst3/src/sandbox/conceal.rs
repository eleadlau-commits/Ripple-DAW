//! What a sandboxed plug-in plays for a block its child didn't answer in time (M26): the least
//! audible stand-in for the block that was lost, and a click-free way back to the plug-in.
//!
//! The choices, for one lost block in a steady sound (the tests below measure each):
//! - **Silence** (an instrument until M26): a step down to zero and back, a click at each end.
//! - **The input, dry** (an effect until M26): a step to the dry level and back; with a gain or
//!   an EQ the level jumps for the block, with a reverb its tail drops out.
//! - **The last block again**: the right level and colour, but a step at both ends (the block's
//!   end doesn't meet its start).
//! - **The last output, mirrored** (chosen): the plug-in's own recent output played backwards
//!   from its last frame, then forwards again (a ping-pong loop over the last [`Conceal::new`]
//!   frames). It starts on the very sample the plug-in last gave, so there is no step; it has
//!   the level and spectrum of what was playing (reversing a few ms keeps both). This is the
//!   idea of waveform substitution in packet loss concealment (ITU-T G.711 Appendix I repeats
//!   the last pitch period; Goodman et al., "Waveform substitution techniques for recovering
//!   missing speech segments in packet voice communications", IEEE Trans. ASSP 34(6), 1986),
//!   without a pitch search, which a late block has no time for.
//!
//!   Its first [`TURN`] frames blend in from the point mirror (the last frame minus the
//!   history: the slope goes on), so even a high tone doesn't kink where the stand-in starts.
//!
//! Then:
//! - **Back to the plug-in**: the first answered block after a loss is crossfaded in from the
//!   stand-in's continuation over [`XFADE`] frames (a raised cosine), so the way back has no
//!   step either.
//! - **A long loss** (a stuck child): a loop of a few ms buzzes if it goes on, so after
//!   [`HOLD`] frames the stand-in fades over [`FADE`] frames to what the plug-in's absence
//!   sounds like: the input, dry, for an effect; silence for an instrument (as G.711 fades
//!   its repetition after 10 ms).
//!
//! Real-time safe: the history is made with the plug-in, and each block is a few passes over
//! its frames.

/// Frames the stand-in holds at full level before it fades: 10 ms.
pub const HOLD: usize = 480;
/// Frames it fades over, to the input (an effect) or silence (an instrument): 10 ms.
pub const FADE: usize = 480;
/// Frames the way back to the plug-in crossfades over (at most a block).
pub const XFADE: usize = 64;

/// Frames a loss's start turns over from the slope the plug-in had to the mirror's.
pub const TURN: usize = 24;

/// The concealment of one plug-in's lost blocks.
pub struct Conceal {
    /// The last frames the plug-in gave (its answers only), each channel a ring.
    hist: [Box<[f32]>; 2],
    /// Where the next frame goes, and how many are held (up to the ring's length).
    at: usize,
    held: usize,
    /// Frames stood in for since the plug-in last answered (0: it is playing).
    lost: usize,
    /// The input's first frames of a block that may be the way back (its dry sound).
    dry: [[f32; XFADE]; 2],
}

impl Conceal {
    /// Holds the last `frames` frames of the plug-in's output (at least two).
    pub fn new(frames: usize) -> Conceal {
        let frames = frames.max(2);
        Conceal {
            hist: [
                vec![0.0; frames].into_boxed_slice(),
                vec![0.0; frames].into_boxed_slice(),
            ],
            at: 0,
            held: 0,
            lost: 0,
            dry: [[0.0; XFADE]; 2],
        }
    }

    /// Frames stood in for since the plug-in last answered (0: it is playing).
    pub fn lost(&self) -> usize {
        self.lost
    }

    /// Forgets the plug-in's output (it was reloaded, or its sound was cut on purpose).
    pub fn reset(&mut self) {
        self.at = 0;
        self.held = 0;
        self.lost = 0;
    }

    /// Before a block is sent while a loss runs: keeps the input's first frames, what the way
    /// back crossfades from for an effect whose stand-in has faded to it.
    pub fn keep_input(&mut self, left: &[f32], right: &[f32]) {
        if self.lost == 0 {
            return;
        }
        for (d, x) in self.dry.iter_mut().zip([left, right]) {
            let k = x.len().min(XFADE);
            d[..k].copy_from_slice(&x[..k]);
        }
    }

    /// A block the plug-in answered (`left`, `right`, `n` frames, are its output): kept, and
    /// after a loss crossfaded in from the stand-in's continuation. `effect`: what it fades to
    /// is the input (kept by [`Conceal::keep_input`]), else silence.
    pub fn answered(&mut self, left: &mut [f32], right: &mut [f32], effect: bool) {
        let n = left.len().min(right.len());
        if self.lost > 0 {
            let x = n.min(XFADE);
            for i in 0..x {
                let w = raised(i, x);
                let g = self.weight(self.lost + i);
                for (c, out) in [&mut *left, &mut *right].into_iter().enumerate() {
                    let plain = if effect { self.dry[c][i] } else { 0.0 };
                    let sub = g * self.mirrored(c, self.lost + i) + (1.0 - g) * plain;
                    out[i] = w * out[i] + (1.0 - w) * sub;
                }
            }
            self.lost = 0;
        }
        // Keeps what the plug-in gave (not the crossfade: the next loss mirrors its sound).
        self.push(&left[..n], &right[..n]);
    }

    /// A block the plug-in answered while it was playing (no loss to come back from): kept.
    pub fn keep(&mut self, left: &[f32], right: &[f32]) {
        debug_assert_eq!(self.lost, 0);
        let n = left.len().min(right.len());
        self.push(&left[..n], &right[..n]);
    }

    /// A block the plug-in didn't answer: `left` and `right` hold the block's input; they get
    /// the stand-in (an effect fades to its input past [`HOLD`], an instrument to silence).
    pub fn stand_in(&mut self, left: &mut [f32], right: &mut [f32], effect: bool) {
        let n = left.len().min(right.len());
        for i in 0..n {
            let g = self.weight(self.lost + i);
            for (c, out) in [&mut *left, &mut *right].into_iter().enumerate() {
                let plain = if effect { out[i] } else { 0.0 };
                out[i] = g * self.mirrored(c, self.lost + i) + (1.0 - g) * plain;
            }
        }
        self.lost = self.lost.saturating_add(n);
    }

    /// The stand-in's weight `k` frames into a loss: whole for [`HOLD`], then down to none
    /// over [`FADE`].
    fn weight(&self, k: usize) -> f32 {
        if self.held < 2 {
            return 0.0;
        }
        match k.checked_sub(HOLD) {
            None => 1.0,
            Some(f) if f < FADE => 1.0 - (f + 1) as f32 / FADE as f32,
            Some(_) => 0.0,
        }
    }

    /// The stand-in's frame `k` into a loss on channel `c`: the history mirrored at its last
    /// frame, a ping-pong loop over what is held. Over its first [`TURN`] frames it turns from
    /// the mirror through the last frame (which goes on with the same slope) to the plain
    /// mirror (whose slope flips: a kink, which a high tone would hear).
    fn mirrored(&self, c: usize, k: usize) -> f32 {
        if self.held < 2 {
            return 0.0;
        }
        let len = self.hist[c].len();
        // The newest frame is at `at - 1`; `back` frames before it.
        let at = |back: usize| self.hist[c][(self.at + len - 1 - back) % len];
        let even = at(ping_pong(k + 1, self.held));
        if k >= TURN {
            return even;
        }
        let odd = 2.0 * at(0) - even;
        odd + raised(k, TURN) * (even - odd)
    }

    fn push(&mut self, left: &[f32], right: &[f32]) {
        let len = self.hist[0].len();
        let n = left.len();
        // Only the ring's length of the newest frames matters.
        let skip = n.saturating_sub(len);
        for c in 0..2 {
            let x = if c == 0 { left } else { right };
            let mut at = self.at;
            for &v in &x[skip..] {
                self.hist[c][at] = v;
                at += 1;
                if at == len {
                    at = 0;
                }
            }
        }
        self.at = (self.at + (n - skip)) % len;
        self.held = (self.held + n - skip).min(len);
    }
}

/// How many frames back from the newest a ping-pong loop over `held` frames is, `u` frames on
/// (mirrored at the newest and the oldest, each played once: 1 → 1 back, `held - 1` → the
/// oldest, then forwards again).
pub fn ping_pong(u: usize, held: usize) -> usize {
    let last = held.max(2) - 1;
    let u = u % (2 * last);
    if u <= last {
        u
    } else {
        2 * last - u
    }
}

/// A raised cosine from 0 to 1 over `x` frames, at frame `i` (centred, so neither end is 0 or
/// 1 exactly).
fn raised(i: usize, x: usize) -> f32 {
    let t = (i as f32 + 0.5) / x as f32;
    0.5 - 0.5 * (std::f32::consts::PI * t).cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: usize = 64;

    /// A steady tone: `hz` at frame `i`.
    fn tone(hz: f32, i: usize) -> f32 {
        (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin() * 0.5
    }

    /// The largest second difference over `y` (a step or a kink shows as a spike).
    fn click(y: &[f32]) -> f32 {
        y.windows(3)
            .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
            .fold(0.0, f32::max)
    }

    /// Ten blocks of a tone through a gain of 0.3, the sixth lost and filled by `fill` (given
    /// the input and the blocks heard so far): what is heard.
    fn through(hz: f32, mut fill: impl FnMut(&mut [f32], &[f32])) -> Vec<f32> {
        let mut out = Vec::new();
        for b in 0..10 {
            let x: Vec<f32> = (0..N).map(|i| tone(hz, b * N + i)).collect();
            let mut y: Vec<f32> = x.iter().map(|v| v * 0.3).collect();
            if b == 5 {
                y.copy_from_slice(&x);
                fill(&mut y, &out);
            }
            out.extend_from_slice(&y);
        }
        out
    }

    fn concealed(hz: f32, effect: bool) -> Vec<f32> {
        let mut c = Conceal::new(256);
        let mut out = Vec::new();
        for b in 0..10 {
            let x: Vec<f32> = (0..N).map(|i| tone(hz, b * N + i)).collect();
            let (mut l, mut r) = (x.clone(), x.clone());
            c.keep_input(&l, &r);
            if b == 5 {
                if !effect {
                    l.fill(0.0);
                    r.fill(0.0);
                }
                c.stand_in(&mut l, &mut r, effect);
            } else {
                for v in l.iter_mut().chain(r.iter_mut()) {
                    *v *= 0.3;
                }
                c.answered(&mut l, &mut r, effect);
            }
            assert_eq!(l, r);
            out.extend_from_slice(&l);
        }
        out
    }

    /// The stand-in for a lost block clicks least of the choices (module notes), for a low and
    /// a high tone, an effect and an instrument: no more than the tone itself bends, where
    /// silence, the dry input and the last block again each step.
    #[test]
    fn the_mirrored_stand_in_clicks_least() {
        for hz in [110.0, 440.0, 1_760.0] {
            let truth = through(hz, |y, _| y.iter_mut().for_each(|v| *v *= 0.3));
            let silent = through(hz, |y, _| y.fill(0.0));
            let dry = through(hz, |_, _| {});
            let again = through(hz, |y, heard| y.copy_from_slice(&heard[heard.len() - N..]));
            let ours = concealed(hz, true);
            let inst = concealed(hz, false);
            let bend = click(&truth);
            let c = |v: &[f32]| click(v);
            // A tone's own second difference, and a little for the mirror's turn (its slope
            // flips) and the crossfade back.
            let allowed = bend * 2.0 + 2e-3;
            println!(
                "{hz} Hz, largest second difference: the tone {bend:.4}, mirrored {:.4} (instrument {:.4}), silence {:.4}, dry {:.4}, the last block again {:.4}",
                c(&ours),
                c(&inst),
                c(&silent),
                c(&dry),
                c(&again)
            );
            assert!(c(&ours) <= allowed, "{hz} Hz: {} > {allowed}", c(&ours));
            assert!(c(&inst) <= allowed, "{hz} Hz: {} > {allowed}", c(&inst));
            for (what, other) in [("silence", &silent), ("dry", &dry), ("again", &again)] {
                assert!(
                    c(&ours) < c(other),
                    "{hz} Hz: ours {} against {what} {}",
                    c(&ours),
                    c(other)
                );
            }
            // And it is near the sound that was lost: the level holds.
            let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
            let lost = 5 * N..6 * N;
            let (a, b) = (rms(&ours[lost.clone()]), rms(&truth[lost]));
            assert!((a / b - 1.0).abs() < 0.35, "{hz} Hz: level {a} against {b}");
        }
    }

    /// The loop runs backwards from the newest frame to the oldest and forwards again, with no
    /// frame played twice in a row.
    #[test]
    fn ping_pong_turns_at_both_ends() {
        let seq: Vec<usize> = (1..=9).map(|u| ping_pong(u, 4)).collect();
        assert_eq!(seq, [1, 2, 3, 2, 1, 0, 1, 2, 3]);
        assert_eq!(ping_pong(1, 1), 1);
    }

    /// A long loss holds, then fades to the input (an effect) or silence (an instrument), and
    /// stays there; the way back starts where the stand-in was.
    #[test]
    fn a_long_loss_fades_to_the_input_or_silence_and_comes_back_without_a_step() {
        for effect in [true, false] {
            let mut c = Conceal::new(256);
            let mut last = 0.0;
            let mut i = 0;
            let mut block = |c: &mut Conceal, lost: bool, last: &mut f32| {
                let x: Vec<f32> = (0..N).map(|k| tone(440.0, i + k)).collect();
                i += N;
                let (mut l, mut r) = (x.clone(), x.clone());
                c.keep_input(&l, &r);
                if lost {
                    if !effect {
                        l.fill(0.0);
                        r.fill(0.0);
                    }
                    c.stand_in(&mut l, &mut r, effect);
                } else {
                    l.iter_mut().for_each(|v| *v *= 0.3);
                    r.iter_mut().for_each(|v| *v *= 0.3);
                    c.answered(&mut l, &mut r, effect);
                }
                let step = (l[0] - *last).abs();
                *last = l[N - 1];
                (l, x, step)
            };
            for _ in 0..8 {
                block(&mut c, false, &mut last);
            }
            let mut steps = Vec::new();
            for b in 0..20 {
                let (l, x, step) = block(&mut c, true, &mut last);
                steps.push(step);
                if b * N >= HOLD + FADE {
                    let want: Vec<f32> = if effect { x } else { vec![0.0; N] };
                    assert_eq!(l, want, "faded to the plain fallback");
                }
            }
            let (_, _, back) = block(&mut c, false, &mut last);
            steps.push(back);
            assert_eq!(c.lost(), 0);
            // A 440 Hz tone at 0.5 moves at most 0.03 a frame; the fade adds a little.
            for s in steps {
                assert!(s < 0.06, "a step of {s}");
            }
        }
    }

    /// Nothing heard yet: the stand-in is the plain fallback.
    #[test]
    fn with_no_history_it_is_the_plain_fallback() {
        let mut c = Conceal::new(256);
        let (mut l, mut r) = (vec![0.25; N], vec![-0.25; N]);
        c.stand_in(&mut l, &mut r, true);
        assert!(l.iter().all(|v| *v == 0.25) && r.iter().all(|v| *v == -0.25));
        c.stand_in(&mut l, &mut r, false);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }
}
