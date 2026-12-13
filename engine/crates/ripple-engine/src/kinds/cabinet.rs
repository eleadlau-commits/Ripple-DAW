//! Cabinet: the speaker cabinet a guitar (or bass) amplifier ([`crate::kinds::amp`]) plays
//! through.
//!
//! **Cabinet** models a speaker cabinet and microphone with fixed filters (no recorded impulse
//! responses): the speaker's low resonance (a resonant high pass) and the closed back's thump,
//! the cone's break-up peaks, the steep roll-off above 4 to 5 kHz, a microphone's presence (a
//! dynamic) or extended top (a condenser), the proximity bass of a close mic, and for a far mic
//! two early reflections from the room. The filters are Robert Bristow-Johnson's cookbook
//! biquads ([`crate::fx::Coefs`]); speaker and microphone figures follow the published
//! measurements summarised in e.g. J. Pakarinen and D. T. Yeh, "A Review of Digital Techniques
//! for Modeling Vacuum-Tube Guitar Amplifiers", Computer Music Journal 33(2), 2009, section 5.

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::fx2::{flush, frames_at, rescale_step};
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::interp::ring_for;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 26;
/// How many numbers its settings take.
pub const FLOATS: usize = CABINET_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/cabinet.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 26,
    key: "cabinet",
    name: "Cabinet",
    role: Role::Audio,
    about: "A guitar speaker cabinet and the microphone in front of it. Pick the speaker (1×12 up to 4×12, or a bass 4×10), a dynamic or condenser mic, and where it sits.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("speaker", "Speaker", &["1x12", "2x12", "4x12", "4x10", "4x10bass"], 1),
        Field::choice("mic", "Mic", &["dynamic", "condenser"], 0),
        Field::choice("position", "Position", &["near", "offAxis", "far"], 0),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 1.0, "")
            .param("Cabinet dry/wet"),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, "dB")
            .param("Cabinet output"),
    ],
    presets: &[
        ("4x12 Close", &[("speaker", Value::Name("4x12"))]),
        ("2x12 Room", &[("speaker", Value::Name("2x12")), ("mic", Value::Name("condenser")), ("position", Value::Name("far"))]),
        ("1x12 Off Axis", &[("speaker", Value::Name("1x12")), ("position", Value::Name("offAxis"))]),
        ("Bass 4x10", &[("speaker", Value::Name("4x10bass"))]),
    ],
    round_trip: Some(|v| {
        CabinetSettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "cabinet", FLOATS, Role::Audio, |m| {
    Box::new(CabinetUnit(Cabinet::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// What it rings on for, seconds.
const SHORT_TAIL_S: f32 = 0.25;

/// Cabinet as the free chain runs it.
#[derive(Default)]
pub struct CabinetUnit(Cabinet);

impl Unit for CabinetUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = CabinetSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.on() {
            (SHORT_TAIL_S * self.0.fs) as u64
        } else {
            0
        }
    }
}

// ---- The DSP ----

/// How many numbers [`CabinetSettings::from_floats`] reads.
pub const CABINET_FLOATS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Speaker {
    #[default]
    OneByTwelve,
    TwoByTwelve,
    FourByTwelve,
    FourByTen,
    FourByTenBass,
}

impl Speaker {
    pub const ALL: [Speaker; 5] = [
        Speaker::OneByTwelve,
        Speaker::TwoByTwelve,
        Speaker::FourByTwelve,
        Speaker::FourByTen,
        Speaker::FourByTenBass,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MicPosition {
    #[default]
    NearOnAxis,
    NearOffAxis,
    Far,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CabinetSettings {
    pub on: bool,
    pub speaker: Speaker,
    /// A condenser microphone (else a dynamic).
    pub condenser: bool,
    pub position: MicPosition,
    pub mix: f32,
    pub output_db: f32,
}

impl Default for CabinetSettings {
    fn default() -> Self {
        Self {
            on: false,
            speaker: Speaker::TwoByTwelve,
            condenser: false,
            position: MicPosition::NearOnAxis,
            mix: 1.0,
            output_db: 0.0,
        }
    }
}

impl CabinetSettings {
    /// on, speaker (1x12 2x12 4x12 4x10 4x10 bass), mic (dynamic condenser), position (near
    /// on-axis, near off-axis, far), mix, output (dB).
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < CABINET_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            speaker: Speaker::ALL
                .get(v[1].max(0.0) as usize)
                .copied()
                .unwrap_or_default(),
            condenser: v[2] != 0.0,
            position: match v[3] as u32 {
                1 => MicPosition::NearOffAxis,
                2 => MicPosition::Far,
                _ => MicPosition::NearOnAxis,
            },
            mix: v[4].clamp(0.0, 1.0),
            output_db: v[5].clamp(-36.0, 12.0),
        })
    }

    pub fn to_floats(&self) -> [f32; CABINET_FLOATS] {
        [
            self.on as u32 as f32,
            self.speaker as u32 as f32,
            self.condenser as u32 as f32,
            self.position as u32 as f32,
            self.mix,
            self.output_db,
        ]
    }
}

/// The cabinet's filter sections.
pub const CAB_SECTIONS: usize = 9;

/// A resonant high pass (the RBJ high pass with its Q) at sample rate `fs`.
fn high_pass_q(freq: f32, q: f32, fs: f64) -> Coefs {
    let w = std::f64::consts::TAU * freq as f64 / fs;
    let (c, s) = (w.cos(), w.sin());
    let alpha = s / (2.0 * q as f64);
    let a0 = 1.0 + alpha;
    Coefs {
        b0: ((1.0 + c) / 2.0 / a0) as f32,
        b1: (-(1.0 + c) / a0) as f32,
        b2: ((1.0 + c) / 2.0 / a0) as f32,
        a1: (-2.0 * c / a0) as f32,
        a2: ((1.0 - alpha) / a0) as f32,
    }
}

/// The filters for a cabinet: each speaker's resonance (Hz, Q), thump (Hz, dB), roll-off (Hz)
/// and break-up peaks; then the microphone and where it stands. At the standard rate.
pub fn cabinet_coefs(s: &CabinetSettings) -> [Coefs; CAB_SECTIONS] {
    cabinet_coefs_at(s, SAMPLE_RATE as f64)
}

/// [`cabinet_coefs`] at sample rate `fs`.
pub fn cabinet_coefs_at(s: &CabinetSettings, fs: f64) -> [Coefs; CAB_SECTIONS] {
    // (resonance, Q, thump Hz, thump dB, roll-off, [(peak Hz, dB, Q); 3])
    type Peaks = [(f32, f32, f32); 3];
    let (res, q, thump, thump_db, rolloff, peaks): (f32, f32, f32, f32, f32, Peaks) =
        match s.speaker {
            Speaker::OneByTwelve => (
                95.0,
                1.1,
                180.0,
                1.0,
                5200.0,
                [(1400.0, 2.5, 1.2), (2600.0, 4.0, 1.6), (3900.0, -5.0, 3.0)],
            ),
            Speaker::TwoByTwelve => (
                85.0,
                1.0,
                140.0,
                2.0,
                4900.0,
                [(1200.0, 2.0, 1.0), (2400.0, 4.5, 1.5), (3600.0, -6.0, 3.0)],
            ),
            Speaker::FourByTwelve => (
                75.0,
                1.2,
                110.0,
                3.5,
                4300.0,
                [(900.0, -2.0, 1.0), (2100.0, 5.0, 1.4), (3300.0, -6.0, 2.5)],
            ),
            Speaker::FourByTen => (
                90.0,
                0.9,
                160.0,
                1.5,
                5600.0,
                [(1600.0, 3.0, 1.2), (3000.0, 4.0, 1.8), (4300.0, -4.0, 3.0)],
            ),
            Speaker::FourByTenBass => (
                48.0,
                0.8,
                90.0,
                3.0,
                3800.0,
                [(700.0, -2.5, 0.9), (1800.0, 3.0, 1.2), (2900.0, -5.0, 2.5)],
            ),
        };
    let (mic_freq, mic_db, top) = if s.condenser {
        (9000.0, 2.0, 1.25)
    } else {
        (5000.0, 4.0, 1.0)
    };
    // Off axis: duller; far: no proximity bass and a little duller.
    let (lp_scale, presence_scale, prox_db) = match s.position {
        MicPosition::NearOnAxis => (1.0, 1.0, 3.0),
        MicPosition::NearOffAxis => (0.62, 0.5, 2.5),
        MicPosition::Far => (0.85, 0.7, -2.0),
    };
    let lp = (rolloff * top * lp_scale).min(16_000.0);
    [
        high_pass_q(res, q, fs),
        Coefs::peak_at(thump, thump_db, 1.4, fs),
        Coefs::low_pass_at(lp, fs),
        Coefs::low_pass_at(lp * 1.15, fs),
        Coefs::peak_at(peaks[0].0, peaks[0].1, peaks[0].2, fs),
        Coefs::peak_at(peaks[1].0, peaks[1].1 * presence_scale, peaks[1].2, fs),
        Coefs::peak_at(peaks[2].0, peaks[2].1, peaks[2].2, fs),
        Coefs::peak_at(
            mic_freq * lp_scale.max(0.75),
            mic_db * presence_scale,
            1.5,
            fs,
        ),
        Coefs::low_shelf_at(160.0, prox_db, fs),
    ]
}

/// The far microphone's two early reflections: delays (frames at the standard rate) and levels.
const ROOM: [(usize, f32); 2] = [(110, 0.32), (247, 0.18)];
const ROOM_LEN: usize = 256;

#[derive(Debug, Clone)]
pub struct Cabinet {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: CabinetSettings,
    filters: [Biquad; CAB_SECTIONS],
    /// The room's ring per channel (a power of two), its reflections at this rate and the
    /// smoothing step after them.
    room: [Vec<f32>; 2],
    taps: [(usize, f32); 2],
    room_a: f32,
    room_lp: [f32; 2],
    at: usize,
}

impl Default for Cabinet {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Cabinet {
    /// A Cabinet for sample rate `fs` (allocates: control side).
    pub fn at_rate(fs: f32) -> Self {
        let len = ring_for(ROOM_LEN, fs);
        Self {
            fs,
            s: CabinetSettings::default(),
            filters: [Biquad::default(); CAB_SECTIONS],
            room: [vec![0.0; len], vec![0.0; len]],
            taps: ROOM.map(|(d, g)| (frames_at(d, fs), g)),
            room_a: rescale_step(0.35, fs),
            room_lp: [0.0; 2],
            at: 0,
        }
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn set(&mut self, s: &CabinetSettings) {
        self.s = *s;
        for (f, c) in self.filters.iter_mut().zip(cabinet_coefs_at(s, self.fs as f64)) {
            f.set(c);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let out = db_to_gain(s.output_db);
        let (dry, wet) = (1.0 - s.mix, s.mix * out);
        let n = left.len().min(right.len());
        let mut done = 0;
        while done < n {
            let len = (n - done).min(256);
            let (l, r) = (&mut left[done..done + len], &mut right[done..done + len]);
            let mut dl = [0.0f32; 256];
            let mut dr = [0.0f32; 256];
            dl[..len].copy_from_slice(l);
            dr[..len].copy_from_slice(r);
            Biquad::cascade(&mut self.filters, l, r);
            if s.position == MicPosition::Far {
                let a = self.room_a;
                let ring = self.room[0].len();
                let mask = ring - 1;
                for i in 0..len {
                    let at = self.at & mask;
                    for (c, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                        // Exactly the ring, every index masked: no bounds checks per tap (its
                        // length follows the rate since M28; M28 performance referee).
                        let buf = &mut self.room[c][..=mask];
                        buf[at] = *x;
                        let mut e = 0.0;
                        for &(d, g) in &self.taps {
                            e += g * buf[(at + ring - d) & mask];
                        }
                        self.room_lp[c] += a * (e - self.room_lp[c]);
                        *x = 0.85 * *x + self.room_lp[c];
                    }
                    self.at = (at + 1) & mask;
                }
            }
            for i in 0..len {
                l[i] = dl[i] * dry + l[i] * wet;
                r[i] = dr[i] * dry + r[i] * wet;
            }
            done += len;
        }
        for v in &mut self.room_lp {
            flush(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cabinet_rolls_off_the_fizz_and_keeps_the_body() {
        for sp in Speaker::ALL {
            let s = CabinetSettings {
                on: true,
                speaker: sp,
                ..Default::default()
            };
            let c = cabinet_coefs(&s);
            let gain = |f: f32| c.iter().map(|k| k.magnitude(f)).product::<f32>();
            let db = |f| 20.0 * gain(f).log10();
            assert!(db(10_000.0) < db(1000.0) - 18.0, "{sp:?}");
            assert!(db(25.0) < db(400.0) - 6.0, "{sp:?}");
        }
        // Off axis is darker than on axis.
        let on = cabinet_coefs(&CabinetSettings::default());
        let off = cabinet_coefs(&CabinetSettings {
            position: MicPosition::NearOffAxis,
            ..Default::default()
        });
        let g = |c: &[Coefs], f| c.iter().map(|k| k.magnitude(f)).product::<f32>();
        assert!(g(&off, 4000.0) < 0.7 * g(&on, 4000.0));
    }

    #[test]
    fn a_far_microphone_hears_the_room() {
        let mut c = Cabinet::default();
        c.set(&CabinetSettings {
            on: true,
            position: MicPosition::Far,
            ..Default::default()
        });
        let mut l = vec![0.0f32; 1024];
        l[0] = 1.0;
        let mut r = l.clone();
        // Twice: the filters glide to their coefficients over the first block.
        c.process(&mut vec![0.0; 1024], &mut vec![0.0; 1024]);
        c.process(&mut l, &mut r);
        let energy = |a: &[f32]| a.iter().map(|x| x * x).sum::<f32>();
        assert!(energy(&l[105..140]) > 0.01 * energy(&l[..100]));
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let c = CabinetSettings {
            on: true,
            speaker: Speaker::FourByTenBass,
            condenser: true,
            position: MicPosition::Far,
            ..Default::default()
        };
        assert_eq!(CabinetSettings::from_floats(&c.to_floats()), Some(c));
    }
}
