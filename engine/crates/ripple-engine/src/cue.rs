//! The cue bus: one sample played once, straight to the output after the master and its meters,
//! as a browser preview is in Live. In the desktop app it is how a preview reaches the audio
//! interface (ASIO) instead of going around it. It never allocates: the sample arrives made,
//! and goes back to the controller when it ends or is replaced.

use crate::Sample;
use std::sync::Arc;

/// Frames a preview takes to fade out when it is stopped or replaced (about 5 ms), so it never
/// clicks.
pub const FADE: usize = 240;

#[derive(Default)]
pub(crate) struct Cue {
    sample: Option<Arc<Sample>>,
    /// The next frame of the sample to play.
    at: usize,
    gain: f32,
}

impl Cue {
    /// Starts `sample` from its start (or stops, `None`) at `gain`; returns the one it held.
    pub fn set(&mut self, sample: Option<Arc<Sample>>, gain: f32) -> Option<Arc<Sample>> {
        self.at = 0;
        self.gain = gain.max(0.0);
        std::mem::replace(&mut self.sample, sample)
    }

    pub fn playing(&self) -> bool {
        self.sample.is_some()
    }

    /// Adds the next `left.len()` frames to the output; returns the sample once it has ended,
    /// to be given back.
    pub fn mix(&mut self, left: &mut [f32], right: &mut [f32]) -> Option<Arc<Sample>> {
        let s = self.sample.as_ref()?;
        let total = s.left.len();
        let n = left.len().min(total.saturating_sub(self.at));
        let g = self.gain;
        for i in 0..n {
            let k = self.at + i;
            // A short fade at the very end, in case the file stops mid-wave.
            let fade = cue_fade(total - k);
            left[i] += s.left[k] * g * fade;
            right[i] += s.right[k] * g * fade;
        }
        self.at += n;
        if self.at >= total {
            self.at = 0;
            return self.sample.take();
        }
        None
    }
}

/// The gain at `left` frames before a preview's end: 1, down to 0 over the last [`FADE`].
pub fn cue_fade(left: usize) -> f32 {
    if left >= FADE {
        1.0
    } else {
        left as f32 / FADE as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_once_then_gives_the_sample_back() {
        let s = Arc::new(Sample::new(vec![1.0; 1000], vec![0.5; 1000]));
        let mut c = Cue::default();
        assert!(c.set(Some(s), 0.5).is_none());
        let (mut l, mut r) = (vec![0.0; 600], vec![0.0; 600]);
        assert!(c.mix(&mut l, &mut r).is_none());
        assert_eq!((l[0], r[0]), (0.5, 0.25));
        let (mut l, mut r) = (vec![0.0; 600], vec![0.0; 600]);
        assert!(c.mix(&mut l, &mut r).is_some(), "ended: handed back");
        assert!(
            l[399] < 0.01 && l[400] == 0.0,
            "faded to its end, then silence"
        );
        assert!(!c.playing());
    }

    #[test]
    fn the_fade_reaches_zero_at_the_end() {
        assert_eq!(cue_fade(FADE * 2), 1.0);
        assert_eq!(cue_fade(0), 0.0);
        assert!((cue_fade(FADE / 2) - 0.5).abs() < 1e-6);
    }
}
