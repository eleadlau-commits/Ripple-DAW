//! The room and the microphones: what turns a dry, close, mono model into something that sounds
//! recorded. Every source is placed on a stage in a shoebox room in front of a spaced pair of
//! microphones, and reaches them three ways:
//!
//! - **Direct sound**: panned with equal power, quieter and a little later the further back it
//!   stands, a touch duller with distance (air absorption), and arriving at the two microphones
//!   a fraction of a millisecond apart, as with a real spaced pair.
//! - **Early reflections**: the first and second order image sources of the room's six walls
//!   (Allen & Berkley, "Image method for efficiently simulating small-room acoustics", JASA 65,
//!   1979), each a tap with its own delay and level at each microphone, so left and right hear a
//!   different pattern that follows the source as it moves.
//! - **Late reverb**: a feedback delay network of eight lines (Jot & Chaigne, "Digital delay
//!   networks for designing artificial reverberators", AES 90, 1991; Smith, *Physical Audio
//!   Signal Processing*, "Feedback Delay Networks"), with a lossless Hadamard mixing matrix,
//!   mutually prime line lengths scaled to the room's mean free path, a first order shelf in
//!   each line that gives `decay_s` at low and middle frequencies and a shorter decay at the
//!   top, two lines' lengths slowly modulated so no mode rings metallic (Dattorro, "Effect
//!   Design part 1", JAES 45, 1997), input diffusion allpasses, and two orthogonal output taps so
//!   the left and right tails are decorrelated (Schlecht & Habets, "On lossless feedback delay
//!   networks", IEEE TSP 65, 2017, for why the orthogonal matrix keeps it stable).
//!
//! Sources are added one at a time with [`Room::add`]; nothing in the room needs to know which
//! source is which, because every path is a fixed delay and gain *scattered* into accumulation
//! rings ahead of the read point (the direct sound that lands inside the current block is
//! written straight to the bus). [`Room::finish`] then reads the rings, filters the shared
//! buses (air absorption, wall absorption) and runs the reverb. Everything is sized in
//! [`Room::new`]; `add` and `finish` never allocate (`tests/room.rs`).

use crate::{BLOCK, SAMPLE_RATE};
use std::f32::consts::PI;

/// The speed of sound in air at about 20 °C (m/s).
pub const SOUND_SPEED: f32 = 343.0;

/// Lines in the late reverb's delay network.
pub const LINES: usize = 8;

/// The highest image-source order used for early reflections.
pub const ER_ORDER: i32 = 2;

/// Image sources up to [`ER_ORDER`]: 6 first order and 18 second order.
pub const ER_TAPS: usize = 24;

/// A room, the microphone pair in it, and the stage in front of the pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoomSpec {
    /// Width (across the stage), depth (stage to back wall) and height, in metres.
    pub size: [f32; 3],
    /// Reverb time to −60 dB at low and middle frequencies (s).
    pub decay_s: f32,
    /// The high frequencies' reverb time as a fraction of `decay_s` (0.2 .. 1).
    pub damping: f32,
    /// Where the highs start decaying faster (Hz): the crossover of each line's shelf.
    pub damping_hz: f32,
    /// Metres from the microphones to a source at `distance` 0, centre stage.
    pub mic_distance: f32,
    /// Metres further back a source at `distance` 1 stands.
    pub stage_depth: f32,
    /// Metres from the far left to the far right of the stage (`pan` −1 .. 1).
    pub stage_width: f32,
    /// Metres between the two microphones (a spaced pair).
    pub mic_spacing: f32,
    /// Height of the microphones (m); sources stand at 1.2 m.
    pub mic_height: f32,
    /// Level of the early reflections (1 = as the image sources give them).
    pub early: f32,
    /// Level of the late reverb: its energy relative to the direct sound of a centred source at
    /// `distance` 0.
    pub wet: f32,
}

impl RoomSpec {
    /// A concert hall: about 2.2 s, a wide stage, the pair a few metres out in front.
    pub fn hall() -> Self {
        Self {
            size: [24.0, 20.0, 12.0],
            decay_s: 2.2,
            damping: 0.4,
            damping_hz: 4000.0,
            mic_distance: 3.5,
            stage_depth: 6.0,
            stage_width: 12.0,
            mic_spacing: 0.4,
            mic_height: 3.5,
            early: 0.8,
            wet: 0.85,
        }
    }

    /// A chamber music room: about 1.2 s, smaller and closer.
    pub fn chamber() -> Self {
        Self {
            size: [14.0, 11.0, 6.0],
            decay_s: 1.2,
            damping: 0.5,
            damping_hz: 4500.0,
            mic_distance: 2.2,
            stage_depth: 3.5,
            stage_width: 6.0,
            mic_spacing: 0.3,
            mic_height: 2.5,
            early: 0.9,
            wet: 0.6,
        }
    }

    /// A recording studio's live room: about 0.5 s, mostly early reflections, a close pair.
    pub fn studio() -> Self {
        Self {
            size: [8.0, 6.5, 3.4],
            decay_s: 0.5,
            damping: 0.55,
            damping_hz: 5500.0,
            mic_distance: 1.2,
            stage_depth: 2.0,
            stage_width: 3.0,
            mic_spacing: 0.2,
            mic_height: 1.8,
            early: 1.0,
            wet: 0.2,
        }
    }

    /// The spec with every field inside a range the room can build.
    fn clamped(mut self) -> Self {
        for s in &mut self.size {
            *s = s.clamp(2.0, 200.0);
        }
        self.decay_s = self.decay_s.clamp(0.1, 20.0);
        self.damping = self.damping.clamp(0.05, 1.0);
        self.damping_hz = self.damping_hz.clamp(200.0, 16_000.0);
        self.mic_distance = self.mic_distance.clamp(0.1, 50.0);
        self.stage_depth = self.stage_depth.clamp(0.0, 100.0);
        self.stage_width = self.stage_width.clamp(0.0, self.size[0]);
        self.mic_spacing = self.mic_spacing.clamp(0.0, 3.0);
        self.mic_height = self.mic_height.clamp(0.2, self.size[2] - 0.1);
        self.early = self.early.clamp(0.0, 4.0);
        self.wet = self.wet.clamp(0.0, 10.0);
        self
    }
}

/// Equal power pan gains `(left, right)` for `pan` −1 (left) .. 1 (right): −3 dB each centred.
pub fn equal_power(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
    (a.cos(), a.sin())
}

/// Average wall reflection coefficient (pressure) for a shoebox room of `size` with reverb time
/// `t60`, from Sabine's formula `T = 0.161 V / (S α)`: `β = √(1 − α)`.
pub fn wall_reflection(size: [f32; 3], t60: f32) -> f32 {
    let [w, d, h] = size;
    let v = w * d * h;
    let s = 2.0 * (w * d + w * h + d * h);
    let alpha = (0.161 * v / (s * t60)).clamp(0.01, 0.99);
    (1.0 - alpha).sqrt()
}

/// The mean free path of a shoebox room, `4 V / S` (m).
pub fn mean_free_path(size: [f32; 3]) -> f32 {
    let [w, d, h] = size;
    4.0 * w * d * h / (2.0 * (w * d + w * h + d * h))
}

/// The image of coordinate `x` in a room `len` long along one axis, `n` reflections over:
/// `n L + x` for even `n`, `n L + L − x` for odd (Allen & Berkley).
pub fn image_coord(x: f32, len: f32, n: i32) -> f32 {
    let base = n as f32 * len;
    if n % 2 == 0 {
        base + x
    } else {
        base + len - x
    }
}

/// The per-pass gains `(dc, nyquist)` of a delay line `m` samples long for reverb times `t_low`
/// and `t_high` (s): each pass loses `60 m / (T fs)` dB (Jot & Chaigne).
pub fn line_gains(m: f32, t_low: f32, t_high: f32) -> (f32, f32) {
    let g = |t: f32| 10f32.powf(-3.0 * m / (t * SAMPLE_RATE));
    (g(t_low), g(t_high))
}

/// A one-pole low-pass coefficient for cutoff `hz`: `y += k (x − y)`.
pub fn one_pole(hz: f32) -> f32 {
    1.0 - (-2.0 * PI * hz / SAMPLE_RATE).exp()
}

/// The smallest prime at or above `n`.
pub fn next_prime(mut n: usize) -> usize {
    let is_prime = |n: usize| {
        n >= 2
            && (2..)
                .take_while(|d| d * d <= n)
                .all(|d| !n.is_multiple_of(d))
    };
    while !is_prime(n) {
        n += 1;
    }
    n
}

/// Eight-point fast Walsh–Hadamard transform, scaled by 1/√8 so it is orthogonal (lossless).
pub fn hadamard8(x: &mut [f32; LINES]) {
    let mut h = 1;
    while h < LINES {
        for i in (0..LINES).step_by(h * 2) {
            for j in i..i + h {
                let (a, b) = (x[j], x[j + h]);
                x[j] = a + b;
                x[j + h] = a - b;
            }
        }
        h *= 2;
    }
    let s = 1.0 / (LINES as f32).sqrt();
    for v in x.iter_mut() {
        *v *= s;
    }
}

/// A point in the room (m): across, depth, height.
type Point = [f32; 3];

fn dist(a: Point, b: Point) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Wide cardioid pickup (0.6 + 0.4 cos θ) of a microphone at `mic` aimed along `axis` (unit, in
/// the horizontal plane) for sound from `from`.
fn pickup(mic: Point, axis: [f32; 2], from: Point) -> f32 {
    let (dx, dy, dz) = (from[0] - mic[0], from[1] - mic[1], from[2] - mic[2]);
    let r = (dx * dx + dy * dy + dz * dz).sqrt().max(1e-6);
    0.6 + 0.4 * (dx * axis[0] + dy * axis[1]) / r
}

/// A Schroeder allpass of fixed length, for diffusing the reverb's input.
struct Allpass {
    buf: Vec<f32>,
    pos: usize,
    g: f32,
}

impl Allpass {
    fn new(len: usize, g: f32) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            pos: 0,
            g,
        }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let d = self.buf[self.pos];
        let v = x + self.g * d;
        self.buf[self.pos] = v;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        d - self.g * v
    }
}

/// Input diffusers per side (lengths in ms, different on each side for decorrelation).
const DIFFUSE_MS: [[f32; 4]; 2] = [[1.13, 2.37, 3.71, 5.29], [1.31, 2.11, 3.97, 4.83]];
const DIFFUSE_G: f32 = 0.6;

/// Early-reflection scatterers per side (ms).
const SCATTER_MS: [[f32; 2]; 2] = [[0.53, 1.71], [0.61, 1.49]];
const SCATTER_G: f32 = 0.5;

/// Geometric spread of the eight line lengths around the room's mean free time.
const LINE_SPREAD: [f32; LINES] = [0.58, 0.67, 0.76, 0.87, 0.98, 1.12, 1.27, 1.45];

/// Signs feeding the left and right sends into the lines (left into even lines, right into odd).
const IN_SIGNS: [f32; LINES] = [1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, -1.0];

/// Output taps: orthogonal sign vectors, so the two sides' tails are uncorrelated.
const OUT_L: [f32; LINES] = [1.0, 1.0, 1.0, 1.0, -1.0, -1.0, -1.0, -1.0];
const OUT_R: [f32; LINES] = [1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0];

/// Lines whose lengths are modulated, with rate (Hz) and depth (ms).
const MODULATED: [(usize, f32, f32); 2] = [(2, 0.37, 0.12), (6, 0.53, 0.09)];

/// Accumulation rings, one pair per path, written ahead of the read point by `add`.
const DRY: usize = 0; // direct sound, beyond the current block
const FAR: usize = 1; // direct sound to be dulled by air absorption
const EARLY: usize = 2; // early reflections, dulled by the walls
const SEND: usize = 3; // into the late reverb
const RINGS: usize = 4;

/// The room: see the module docs.
pub struct Room {
    spec: RoomSpec,
    /// `[path][side]` accumulation rings, each `mask + 1` long.
    rings: [[Vec<f32>; 2]; RINGS],
    mask: usize,
    /// Read point of the rings: the first sample of the current block.
    head: usize,
    /// The two microphones and where they point.
    mics: [Point; 2],
    axes: [[f32; 2]; 2],
    /// Distance from a centred source at `distance` 0 to the middle of the pair.
    r_ref: f32,
    /// Depth of the stage's front line (distance 0).
    stage_y: f32,
    /// `(nx, ny, nz)` and reflection-order gain of each early reflection.
    images: [([i32; 3], f32); ER_TAPS],
    /// Delay (samples) from the direct sound to the late reverb's input.
    late_delay: usize,
    /// One-pole states and coefficients: far-bus air absorption and early-bus wall absorption.
    air_k: f32,
    wall_k: f32,
    air_state: [f32; 2],
    wall_state: [f32; 2],
    diffusers: [[Allpass; 4]; 2],
    /// Short allpasses that spread each early reflection into a small cluster, as a real wall's
    /// uneven surface does.
    scatterers: [[Allpass; 2]; 2],
    // The late reverb.
    lines: [Vec<f32>; LINES],
    line_mask: [usize; LINES],
    line_len: [f32; LINES],
    write: usize,
    /// Per line shelf: `y = g_hf x + (g_dc − g_hf) lp(x)`.
    shelf_lp: [f32; LINES],
    shelf_k: f32,
    g_dc: [f32; LINES],
    g_hf: [f32; LINES],
    /// Quadrature oscillators `(cos, sin, step cos, step sin)` and depth (samples) per modulated
    /// line.
    lfo: [(f32, f32, f32, f32, f32); 2],
    tail_gain: f32,
    /// A tiny constant that keeps the loop's filters out of denormal numbers.
    anti_denormal: f32,
}

impl Room {
    /// Builds the room and sizes every buffer it will use.
    pub fn new(spec: RoomSpec) -> Self {
        let spec = spec.clamped();
        let [w, d, h] = spec.size;
        // The stage's front line is `mic_distance` in front of the pair; the back of the stage
        // `stage_depth` further. Keep both inside the room.
        let back = (0.08 * d).clamp(0.8, 1.6);
        let mic_y = (back + spec.stage_depth + spec.mic_distance).min(d - 0.5);
        let stage_y = (mic_y - spec.mic_distance).max(back);
        let half = spec.mic_spacing / 2.0;
        let mics = [
            [w / 2.0 - half, mic_y, spec.mic_height],
            [w / 2.0 + half, mic_y, spec.mic_height],
        ];
        // The pair faces the stage (−y), each capsule turned 40° outwards.
        let turn = 40f32.to_radians();
        let axes = [[-turn.sin(), -turn.cos()], [turn.sin(), -turn.cos()]];
        let centre = [w / 2.0, mic_y, spec.mic_height];
        let r_ref = dist(centre, [w / 2.0, stage_y, 1.2]).max(0.1);

        let beta = wall_reflection(spec.size, spec.decay_s);
        let mut images = [([0; 3], 0.0); ER_TAPS];
        let mut k = 0;
        for nx in -ER_ORDER..=ER_ORDER {
            for ny in -ER_ORDER..=ER_ORDER {
                for nz in -ER_ORDER..=ER_ORDER {
                    let order = nx.abs() + ny.abs() + nz.abs();
                    if order == 0 || order > ER_ORDER {
                        continue;
                    }
                    images[k] = ([nx, ny, nz], beta.powi(order));
                    k += 1;
                }
            }
        }
        debug_assert_eq!(k, ER_TAPS);

        let mfp = mean_free_path(spec.size);

        // The rings hold the farthest image source plus a block.
        let far = dist([0.0; 3], [3.0 * w, 3.0 * d, 3.0 * h]) / SOUND_SPEED * SAMPLE_RATE;
        let need = (far + mfp / SOUND_SPEED * SAMPLE_RATE) as usize + 4 * BLOCK;
        let len = need.next_power_of_two();
        let ring = || [vec![0.0; len], vec![0.0; len]];

        // Line lengths around the mean free time, kept between 25 and 50 ms so the modes stay
        // dense in a small room and the echoes dense in a large one.
        let mean_ms = (mfp / SOUND_SPEED * 1000.0).clamp(25.0, 50.0);
        let mut line_len = [0.0; LINES];
        let mut prev = 0;
        for (i, l) in line_len.iter_mut().enumerate() {
            let m = next_prime(
                ((mean_ms * LINE_SPREAD[i] / 1000.0 * SAMPLE_RATE) as usize).max(prev + 1),
            );
            prev = m;
            *l = m as f32;
        }
        // The late reverb comes out of its shortest line from about half a mean free time after
        // the direct sound, its input diffusers smearing the onset so it fills in under the
        // early reflections.
        let onset = 0.5 * mfp / SOUND_SPEED * SAMPLE_RATE;
        let late_delay = (onset - line_len[0]).max(0.0) as usize;
        let t_high = spec.decay_s * spec.damping;
        let mut g_dc = [0.0; LINES];
        let mut g_hf = [0.0; LINES];
        for i in 0..LINES {
            (g_dc[i], g_hf[i]) = line_gains(line_len[i], spec.decay_s, t_high);
        }
        let mut lfo = [(1.0, 0.0, 1.0, 0.0, 0.0); 2];
        for (o, &(_, hz, ms)) in lfo.iter_mut().zip(&MODULATED) {
            let step = 2.0 * PI * hz / SAMPLE_RATE;
            *o = (1.0, 0.0, step.cos(), step.sin(), ms / 1000.0 * SAMPLE_RATE);
        }
        let max_depth = lfo.iter().fold(0f32, |m, o| m.max(o.4));
        let mut line_mask = [0; LINES];
        let lines = std::array::from_fn(|i| {
            let n = (line_len[i] + max_depth + 4.0) as usize;
            let n = n.next_power_of_two();
            line_mask[i] = n - 1;
            vec![0.0; n]
        });

        // The tail's level: the network's impulse energy is about (lines fed / LINES) times the
        // mean of 1 / m (the share of each line's energy leaving per sample) times the energy
        // time constant T fs / (6 ln 10). Scale it so `wet` is the tail's energy over the direct
        // sound's, for a centred source at distance 0 (whose direct energy is 1 / 2 per side).
        let inv_m = line_len.iter().map(|m| 1.0 / m).sum::<f32>() / LINES as f32;
        let tau = spec.decay_s * SAMPLE_RATE / (6.0 * std::f32::consts::LN_10);
        let fed = 0.5; // each side's send (1/√2 centred, squared) into half the lines ...
        let energy = fed * (LINES as f32 / 2.0) * inv_m * tau / LINES as f32 * 2.0;
        let tail_gain = (spec.wet * 0.5 / energy).sqrt();

        let diffusers = std::array::from_fn(|side| {
            std::array::from_fn(|i| {
                Allpass::new(
                    (DIFFUSE_MS[side][i] / 1000.0 * SAMPLE_RATE) as usize,
                    DIFFUSE_G,
                )
            })
        });

        let scatterers = std::array::from_fn(|side| {
            std::array::from_fn(|i| {
                Allpass::new(
                    (SCATTER_MS[side][i] / 1000.0 * SAMPLE_RATE) as usize,
                    SCATTER_G,
                )
            })
        });

        Self {
            spec,
            scatterers,
            rings: [ring(), ring(), ring(), ring()],
            mask: len - 1,
            head: 0,
            mics,
            axes,
            r_ref,
            stage_y,
            images,
            late_delay,
            air_k: one_pole(5000.0),
            wall_k: one_pole((spec.damping_hz * 2.0).min(12_000.0)),
            air_state: [0.0; 2],
            wall_state: [0.0; 2],
            diffusers,
            lines,
            line_mask,
            line_len,
            write: 0,
            shelf_lp: [0.0; LINES],
            shelf_k: one_pole(spec.damping_hz),
            g_dc,
            g_hf,
            lfo,
            tail_gain,
            anti_denormal: 1e-20,
        }
    }

    /// The spec the room was built from (after clamping).
    pub fn spec(&self) -> &RoomSpec {
        &self.spec
    }

    /// The late reverb's line lengths (samples, the modulated ones at their centre).
    pub fn line_lengths(&self) -> [f32; LINES] {
        self.line_len
    }

    /// Where a source at `pan` and `distance` stands.
    fn source(&self, pan: f32, distance: f32) -> Point {
        let w = self.spec.size[0];
        let x = (w / 2.0 + pan * self.spec.stage_width / 2.0).clamp(0.1, w - 0.1);
        let y = (self.stage_y - distance * self.spec.stage_depth).max(0.1);
        [x, y, 1.2]
    }

    /// Adds one mono source at `pan` (−1 left .. 1 right) and `distance` (0 near .. 1 far) into
    /// the stereo bus (call once per source per block, adding). The direct sound that arrives
    /// within this block is added to `left` and `right` now; everything later (the rest of the
    /// direct sound, the reflections and the reverb) comes out of [`Room::finish`].
    pub fn add(
        &mut self,
        mono: &[f32],
        pan: f32,
        distance: f32,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let n = mono.len().min(left.len()).min(right.len());
        let x = &mono[..n];
        let pan = if pan.is_finite() {
            pan.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let distance = if distance.is_finite() {
            distance.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let src = self.source(pan, distance);
        let (gl, gr) = equal_power(pan);
        let pans = [gl, gr];
        let to_samples = SAMPLE_RATE / SOUND_SPEED;
        // Air absorption: a share of the direct sound goes through the dull bus, more the further
        // back the source stands.
        let air = 0.7 * distance;
        let (head, mask) = (self.head, self.mask);

        for side in 0..2 {
            let r = dist(src, self.mics[side]);
            let delay = ((r - self.r_ref).max(0.0) * to_samples).round() as usize;
            let g = pans[side] * self.r_ref / r;
            let out: &mut [f32] = if side == 0 { left } else { right };
            // Direct, clear: in-block now, the rest into the ring.
            let clear = g * (1.0 - air);
            let [dry, far, _, _] = &mut self.rings;
            for (i, &s) in x.iter().enumerate() {
                let j = i + delay;
                if j < n {
                    out[j] += clear * s;
                } else {
                    dry[side][(head + j) & mask] += clear * s;
                }
            }
            scatter(&mut far[side], mask, head + delay, g * air, x);

            // Early reflections: each image source, seen by this microphone.
            let gain = self.spec.early * self.r_ref;
            for &(nn, order_gain) in &self.images {
                let img = [
                    image_coord(src[0], self.spec.size[0], nn[0]),
                    image_coord(src[1], self.spec.size[1], nn[1]),
                    image_coord(src[2], self.spec.size[2], nn[2]),
                ];
                let ri = dist(img, self.mics[side]);
                let delay = ((ri - self.r_ref).max(0.0) * to_samples).round() as usize;
                let g = gain * order_gain / ri * pickup(self.mics[side], self.axes[side], img);
                scatter(&mut self.rings[EARLY][side], mask, head + delay, g, x);
            }

            // The reverb's send: the same for every distance (the diffuse field fills the room),
            // panned so the tail leans a little towards the source's side.
            let delay = delay + self.late_delay;
            scatter(
                &mut self.rings[SEND][side],
                mask,
                head + delay,
                pans[side],
                x,
            );
        }
    }

    /// Renders the room's reverb tail for this block into the bus (call once per block after all
    /// [`Room::add`]s). Blocks are at most [`BLOCK`] samples.
    pub fn finish(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        debug_assert!(n <= BLOCK);
        for i in 0..n {
            let idx = (self.head + i) & self.mask;
            let mut take = |path: usize, side: usize| {
                let v = self.rings[path][side][idx];
                self.rings[path][side][idx] = 0.0;
                v
            };
            let dry = [take(DRY, 0), take(DRY, 1)];
            let far = [take(FAR, 0), take(FAR, 1)];
            let early = [take(EARLY, 0), take(EARLY, 1)];
            let send = [take(SEND, 0), take(SEND, 1)];
            // A tiny alternating offset into every filter keeps them out of denormal numbers
            // (which would make a silent room hundreds of times slower) once sound dies away.
            self.anti_denormal = -self.anti_denormal;
            let tiny = self.anti_denormal;
            let mut out = [0.0; 2];
            for side in 0..2 {
                self.air_state[side] += self.air_k * (far[side] + tiny - self.air_state[side]);
                let mut e = early[side] + tiny;
                for ap in &mut self.scatterers[side] {
                    e = ap.tick(e);
                }
                self.wall_state[side] += self.wall_k * (e - self.wall_state[side]);
                out[side] = dry[side] + self.air_state[side] + self.wall_state[side];
            }
            let mut u = [0.0; 2];
            for side in 0..2 {
                let mut s = send[side] + tiny;
                for ap in &mut self.diffusers[side] {
                    s = ap.tick(s);
                }
                u[side] = s;
            }
            let (tl, tr) = self.tail(u);
            left[i] += out[0] + tl;
            right[i] += out[1] + tr;
        }
        self.head = self.head.wrapping_add(n);
        // Keep the oscillators on the unit circle.
        for o in &mut self.lfo {
            let r = (o.0 * o.0 + o.1 * o.1).sqrt();
            o.0 /= r;
            o.1 /= r;
        }
    }

    /// One sample of the late reverb for diffused sends `u` (left, right).
    #[inline]
    fn tail(&mut self, u: [f32; 2]) -> (f32, f32) {
        let mut o = [0.0; LINES];
        for (i, oi) in o.iter_mut().enumerate() {
            let mask = self.line_mask[i];
            *oi = self.lines[i][(self.write.wrapping_sub(self.line_len[i] as usize)) & mask];
        }
        for (k, &(line, _, _)) in MODULATED.iter().enumerate() {
            let l = &mut self.lfo[k];
            let (c, s) = (l.0 * l.2 - l.1 * l.3, l.1 * l.2 + l.0 * l.3);
            l.0 = c;
            l.1 = s;
            let d = self.line_len[line] + l.4 * s;
            let di = d as usize;
            let fr = d - di as f32;
            let mask = self.line_mask[line];
            let a = self.lines[line][self.write.wrapping_sub(di) & mask];
            let b = self.lines[line][self.write.wrapping_sub(di + 1) & mask];
            o[line] = a + fr * (b - a);
        }
        let mut tl = 0.0;
        let mut tr = 0.0;
        for i in 0..LINES {
            tl += OUT_L[i] * o[i];
            tr += OUT_R[i] * o[i];
        }
        // Each line's shelf: decay_s below the crossover, decay_s × damping above.
        let mut v = o;
        for (i, vi) in v.iter_mut().enumerate() {
            let lp = &mut self.shelf_lp[i];
            *lp += self.shelf_k * (*vi - *lp);
            *vi = self.g_hf[i] * *vi + (self.g_dc[i] - self.g_hf[i]) * *lp;
        }
        hadamard8(&mut v);
        for i in 0..LINES {
            let x = v[i] + IN_SIGNS[i] * u[i % 2] + self.anti_denormal;
            let mask = self.line_mask[i];
            self.lines[i][self.write & mask] = x;
        }
        self.write = self.write.wrapping_add(1);
        let g = self.tail_gain / (LINES as f32).sqrt();
        (tl * g, tr * g)
    }

    /// The room's stereo impulse response for a unit impulse at `pan` and `distance`, `seconds`
    /// long. For tests and examples: it allocates its output.
    pub fn impulse_response(
        &mut self,
        seconds: f32,
        pan: f32,
        distance: f32,
    ) -> (Vec<f32>, Vec<f32>) {
        let n = (seconds * SAMPLE_RATE) as usize;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        let mut x = [0.0f32; BLOCK];
        x[0] = 1.0;
        for (b, (lb, rb)) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)).enumerate() {
            let len = lb.len();
            self.add(&x[..len], pan, distance, lb, rb);
            self.finish(lb, rb);
            if b == 0 {
                x[0] = 0.0;
            }
        }
        (l, r)
    }
}

/// Adds `g x` into `ring` starting at `at` (wrapped by `mask`).
#[inline]
fn scatter(ring: &mut [f32], mask: usize, at: usize, g: f32, x: &[f32]) {
    if g == 0.0 {
        return;
    }
    for (i, &s) in x.iter().enumerate() {
        ring[(at + i) & mask] += g * s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_power_is_constant_power() {
        for p in [-1.0, -0.3, 0.0, 0.5, 1.0] {
            let (l, r) = equal_power(p);
            assert!((l * l + r * r - 1.0).abs() < 1e-6);
        }
        assert!(equal_power(-1.0).1.abs() < 1e-6);
    }

    #[test]
    fn hadamard_is_orthogonal() {
        let mut x = [1.0, -2.0, 0.5, 3.0, 0.0, 1.0, -1.0, 2.0];
        let e0: f32 = x.iter().map(|v| v * v).sum();
        hadamard8(&mut x);
        let e1: f32 = x.iter().map(|v| v * v).sum();
        assert!((e0 - e1).abs() < 1e-4);
    }

    #[test]
    fn images_reflect_across_walls() {
        assert_eq!(image_coord(2.0, 10.0, 0), 2.0);
        assert_eq!(image_coord(2.0, 10.0, 1), 18.0);
        assert_eq!(image_coord(2.0, 10.0, -1), -2.0);
        assert_eq!(image_coord(2.0, 10.0, 2), 22.0);
    }

    #[test]
    fn line_gains_give_the_reverb_time() {
        let (g, h) = line_gains(1000.0, 2.0, 1.0);
        // 2 s is 96 000 samples: 96 passes of 1000 lose 60 dB.
        assert!((20.0 * g.log10() * 96.0 + 60.0).abs() < 0.01);
        assert!(h < g);
    }

    #[test]
    fn primes() {
        assert_eq!(next_prime(1000), 1009);
        assert_eq!(next_prime(13), 13);
    }
}
