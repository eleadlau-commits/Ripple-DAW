//! Shaper (code 86, a modulator): a looped curve through up to 16 breakpoints, free in Hz or on
//! the song's beat; its value (0..1, once a block) drives its mappings as a rack's macro does
//! ([`crate::modulators`]). Its rate and smoothing read the sample rate from the context each
//! block.

use ripple_device_sdk::{Field, Manifest, Saved};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::instrument::InstrumentInfo;
use crate::modulators::{advance, smoothing_at};

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const SHAPER: u16 = 86;
/// The Shaper's most breakpoints.
pub const SHAPER_POINTS: usize = 16;
/// How many numbers its settings take.
pub const SHAPER_N: usize = 8 + 2 * SHAPER_POINTS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/shaper.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 86,
    key: "shaper",
    name: "Shaper",
    role: Role::Audio,
    about: "Draws a shape over time, with up to 16 points, and uses it to move other controls. It runs free or on the beat. Map it to any parameter on the track.",
    fields: &[
        Field::flag("on", "On", false),
        Field::flag("sync", "Sync", true).saved(Saved::Truthy),
        Field::log("rate", "Rate", 0.01, 40.0, 1.0, "Hz")
            .param("Shaper rate"),
        Field::linear("beats", "Beats", 0.0625, 64.0, 4.0, ""),
        Field::linear("amount", "Amount", 0.0, 1.0, 1.0, "")
            .param("Shaper amount"),
        Field::linear("offset", "Offset", 0.0, 1.0, 0.0, "")
            .param("Shaper offset"),
        Field::linear("count", "Count", 0.0, 1.0, 0.0, "").computed(),
        Field::linear("smooth", "Smooth", 0.0, 1.0, 0.0, ""),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(SHAPER, "shaper", SHAPER_N, Role::Audio, |_| {
    Box::<ShaperUnit>::default()
})
.modulator()
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

// ---- The modulator ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShaperSettings {
    pub on: bool,
    pub sync: bool,
    pub hz: f32,
    pub beats: f32,
    pub amount: f32,
    pub offset: f32,
    /// How many breakpoints are used (2..=16).
    pub count: usize,
    /// Glides its value, 0..1 (0 to 500 ms).
    pub smooth: f32,
    /// The breakpoints (x 0..1 along the cycle, y 0..1), sorted by x.
    pub points: [(f32, f32); SHAPER_POINTS],
}

impl Default for ShaperSettings {
    fn default() -> Self {
        let mut points = [(1.0, 0.0); SHAPER_POINTS];
        // A ramp up and back down.
        points[0] = (0.0, 0.0);
        points[1] = (0.5, 1.0);
        points[2] = (1.0, 0.0);
        Self {
            on: false,
            sync: true,
            hz: 1.0,
            beats: 4.0,
            amount: 1.0,
            offset: 0.0,
            count: 3,
            smooth: 0.0,
            points,
        }
    }
}

impl ShaperSettings {
    /// on, sync, rate (Hz), beats, amount, offset, count, smooth, then 16 breakpoints as x, y.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < SHAPER_N {
            return None;
        }
        let count = (v[6].max(0.0) as usize).clamp(2, SHAPER_POINTS);
        let mut points = [(1.0f32, 0.0f32); SHAPER_POINTS];
        let mut last = 0.0f32;
        for (k, p) in points.iter_mut().enumerate().take(count) {
            // In order along the cycle, each at or after the one before.
            let x = v[8 + 2 * k].clamp(last, 1.0);
            *p = (x, v[9 + 2 * k].clamp(0.0, 1.0));
            last = x;
        }
        Some(Self {
            on: v[0] != 0.0,
            sync: v[1] != 0.0,
            hz: v[2].clamp(0.01, 40.0),
            beats: v[3].clamp(1.0 / 16.0, 64.0),
            amount: v[4].clamp(0.0, 1.0),
            offset: v[5].clamp(0.0, 1.0),
            count,
            smooth: v[7].clamp(0.0, 1.0),
            points,
        })
    }

    pub fn to_floats(&self) -> [f32; SHAPER_N] {
        let b = |x: bool| x as u32 as f32;
        let mut v = [0.0; SHAPER_N];
        v[..8].copy_from_slice(&[
            b(self.on),
            b(self.sync),
            self.hz,
            self.beats,
            self.amount,
            self.offset,
            self.count as f32,
            self.smooth,
        ]);
        for (k, (x, y)) in self.points.iter().enumerate() {
            v[8 + 2 * k] = *x;
            v[9 + 2 * k] = *y;
        }
        v
    }
}

/// The Shaper's curve at `phase` (0..1): straight lines between its breakpoints, the first
/// level held before the first and the last after the last.
pub fn shape_at(points: &[(f32, f32)], phase: f32) -> f32 {
    let Some(&(x0, y0)) = points.first() else {
        return 0.5;
    };
    if phase <= x0 {
        return y0;
    }
    for w in points.windows(2) {
        let ((xa, ya), (xb, yb)) = (w[0], w[1]);
        if phase <= xb {
            return if xb - xa > 1e-6 {
                ya + (yb - ya) * (phase - xa) / (xb - xa)
            } else {
                yb
            };
        }
    }
    points.last().map_or(0.5, |p| p.1)
}

#[derive(Debug, Clone)]
pub struct ShaperUnit {
    s: ShaperSettings,
    phase: f64,
    value: f32,
}

impl Default for ShaperUnit {
    fn default() -> Self {
        Self {
            s: ShaperSettings::default(),
            phase: 0.0,
            value: 0.5,
        }
    }
}

impl Unit for ShaperUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = ShaperSettings::from_floats(&clean::<SHAPER_N>(v)) {
            self.s = s;
        }
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], ctx: &Ctx) {
        let s = self.s;
        let n = l.len();
        self.phase = advance(self.phase, s.sync, s.hz, s.beats, n, ctx);
        let p = ((self.phase + s.offset as f64).rem_euclid(1.0)) as f32;
        let y = shape_at(&s.points[..s.count], p);
        let target = (0.5 + s.amount * (y - 0.5)).clamp(0.0, 1.0);
        self.value += (target - self.value) * smoothing_at(500.0 * s.smooth, n, ctx.sample_rate);
    }
    fn modulation(&self) -> Option<f32> {
        self.s.on.then_some(self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_rate_holds_in_hz_at_every_rate() {
        // On, free at 1 Hz, its default ramp up and down: at the top half a second in.
        let s = ShaperSettings {
            on: true,
            sync: false,
            hz: 1.0,
            ..Default::default()
        };
        for fs in RATES {
            let mut u = ShaperUnit::default();
            u.set(&s.to_floats());
            let c = ctx(fs);
            let n = (fs * 0.5) as usize;
            let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
            blocks(&mut l, &mut r, |a, b| u.process(a, b, &c));
            let v = u.modulation().unwrap();
            assert!(v > 0.98, "{fs}: {v}");
        }
    }
}
