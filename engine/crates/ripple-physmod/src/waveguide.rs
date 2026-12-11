//! Waveguide parts: a delay line read at a fractional length, and the loss at a string's end.

/// A delay line of fixed capacity, made up front. Reading and writing never allocate.
#[derive(Debug, Clone)]
pub struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    /// A line that can delay by up to `max` samples.
    pub fn new(max: usize) -> Self {
        Self {
            buf: vec![0.0; max.max(4) + 2],
            pos: 0,
        }
    }

    /// The longest delay it can give.
    pub fn max(&self) -> f32 {
        (self.buf.len() - 2) as f32
    }

    /// The value written `d` samples ago (1 to [`Delay::max`]), between samples by straight
    /// line. Read before this sample's [`Delay::write`].
    pub fn read(&self, d: f32) -> f32 {
        let d = d.clamp(1.0, self.max());
        let whole = d.floor();
        let frac = d - whole;
        let n = self.buf.len();
        let i = (self.pos + n + 1 - whole as usize) % n;
        let j = (i + n - 1) % n;
        self.buf[i] + frac * (self.buf[j] - self.buf[i])
    }

    pub fn write(&mut self, x: f32) {
        self.pos = (self.pos + 1) % self.buf.len();
        self.buf[self.pos] = x;
    }

    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

/// The loss where a string ends: a gain below 1 and a one-pole lowpass, so the highs die first.
#[derive(Debug, Clone, Copy, Default)]
pub struct Loss {
    y: f32,
}

impl Loss {
    /// One sample: `gain` per reflection, `bright` 0 (dull) to 1 (no filtering).
    pub fn step(&mut self, x: f32, gain: f32, bright: f32) -> f32 {
        let a = 1.0 - bright.clamp(0.05, 1.0);
        self.y = (1.0 - a) * x + a * self.y;
        gain * self.y
    }

    /// Samples of delay the filter adds at low frequencies, to take off the string's length so
    /// it stays in tune.
    pub fn lag(bright: f32) -> f32 {
        let a = 1.0 - bright.clamp(0.05, 1.0);
        a / (1.0 - a)
    }

    /// The same, exactly, at `w` radians per sample: the filter delays the highs less.
    pub fn lag_at(bright: f32, w: f32) -> f32 {
        let a = 1.0 - bright.clamp(0.05, 1.0);
        if w <= 1e-6 {
            return Self::lag(bright);
        }
        (a * w.sin()).atan2(1.0 - a * w.cos()) / w
    }

    pub fn clear(&mut self) {
        self.y = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_by_whole_and_part_samples() {
        let mut d = Delay::new(16);
        for i in 0..20 {
            d.write(i as f32);
        }
        // Last written 19.
        assert_eq!(d.read(1.0), 19.0);
        assert_eq!(d.read(5.0), 15.0);
        assert!((d.read(2.5) - 17.5).abs() < 1e-6);
    }

    #[test]
    fn loss_passes_steady_signal_at_its_gain() {
        let mut l = Loss::default();
        let mut y = 0.0;
        for _ in 0..1000 {
            y = l.step(1.0, 0.9, 0.5);
        }
        assert!((y - 0.9).abs() < 1e-4);
        assert!((Loss::lag(0.5) - 1.0).abs() < 1e-6);
        assert!((Loss::lag_at(0.5, 1e-4) - 1.0).abs() < 1e-3);
        assert!(Loss::lag_at(0.5, 0.5) < 1.0);
    }
}
