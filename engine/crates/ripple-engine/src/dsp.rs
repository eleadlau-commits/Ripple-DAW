//! The arithmetic of one block. Plain functions over slices, no state, no allocation.

use crate::Clip;

/// Left and right gains for a gain and a pan (-1..1), constant power: equal loudness as a
/// sound moves across, -3 dB each side at the centre.
pub fn pan_gains(gain: f32, pan: f32) -> [f32; 2] {
    let pan = pan.clamp(-1.0, 1.0);
    // Exact at the edges: cos(pi/2) in f32 is not quite zero, and a hard pan must be silent
    // on the other side.
    if pan == -1.0 {
        return [gain, 0.0];
    }
    if pan == 1.0 {
        return [0.0, gain];
    }
    let theta = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
    [gain * theta.cos(), gain * theta.sin()]
}

/// Adds the part of `clip` that sounds in the block starting at timeline frame `from` into
/// `left` and `right`. Returns whether anything sounded.
pub(crate) fn mix_clip(clip: &Clip, from: u64, left: &mut [f32], right: &mut [f32]) -> bool {
    let n = left.len() as u64;
    let a = from.max(clip.start);
    let b = (from + n).min(clip.end());
    if a >= b {
        return false;
    }
    let src = &clip.sample;
    let fade_in = clip.fade_in as u64;
    let fade_out = clip.fade_out as u64;
    for t in a..b {
        let into = t - clip.start; // frames into the clip
        let mut g = clip.gain;
        if into < fade_in {
            g *= into as f32 / fade_in as f32;
        }
        let left_over = clip.len - into;
        if left_over < fade_out {
            g *= left_over as f32 / fade_out as f32;
        }
        let s = (clip.offset + into) as usize;
        let o = (t - from) as usize;
        left[o] += src.left[s] * g;
        right[o] += src.right[s] * g;
    }
    true
}

/// Adds `src` into `dst`.
pub(crate) fn add(src: &[f32], dst: &mut [f32]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d += s;
    }
}

/// Latency compensation for a recording that the engine saw start at timeline frame `start`:
/// the audio really belongs `offset` frames earlier. Returns the corrected start and how many
/// frames to drop from the front (when it would start before the timeline's zero).
pub(crate) fn compensate(start: u64, offset: u64) -> (u64, usize) {
    if start >= offset {
        (start - offset, 0)
    } else {
        (0, (offset - start) as usize)
    }
}

/// Adds `src` into `dst`, scaled by gains ramping linearly from `from` to `to` across the
/// block (so gain, pan and mute changes never click). Returns the peak of what was added.
pub(crate) fn apply_ramp_add(
    src_l: &[f32],
    src_r: &[f32],
    from: [f32; 2],
    to: [f32; 2],
    dst_l: &mut [f32],
    dst_r: &mut [f32],
) -> f32 {
    let n = src_l.len();
    let step = [(to[0] - from[0]) / n as f32, (to[1] - from[1]) / n as f32];
    let mut peak = 0.0f32;
    for i in 0..n {
        let k = (i + 1) as f32;
        let l = src_l[i] * (from[0] + step[0] * k);
        let r = src_r[i] * (from[1] + step[1] * k);
        dst_l[i] += l;
        dst_r[i] += r;
        peak = peak.max(l.abs()).max(r.abs());
    }
    peak
}

/// Scales both channels by a gain ramping from `from` to `to`. Returns the left and right peaks.
pub(crate) fn ramp_in_place(left: &mut [f32], right: &mut [f32], from: f32, to: f32) -> [f32; 2] {
    let n = left.len();
    let step = (to - from) / n as f32;
    let mut peaks = [0.0f32; 2];
    for i in 0..n {
        let g = from + step * (i + 1) as f32;
        left[i] *= g;
        right[i] *= g;
        peaks[0] = peaks[0].max(left[i].abs());
        peaks[1] = peaks[1].max(right[i].abs());
    }
    peaks
}
