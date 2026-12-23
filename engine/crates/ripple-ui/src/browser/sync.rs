//! Sync on the preview (N7d; preview.js syncRate, toNextBeat): with Sync on, a loop (a sound
//! longer than a second with a tempo found in it) is heard at the song's tempo, its length
//! changed by the engine's time-stretch so its pitch stays, and, while the song plays, it starts
//! on the next beat. A one-shot (no tempo, or too far off to be the same groove) plays as it is.

/// The speed that brings a loop at `bpm` to the song's `song_bpm`; 1 if either has no tempo.
/// Half or double time is the same groove: whichever is nearest 1 (0.75 to 1.5).
pub fn sync_rate(bpm: Option<f64>, song_bpm: f64) -> f64 {
    let Some(bpm) = bpm.filter(|b| *b > 0.0) else {
        return 1.0;
    };
    if song_bpm.is_nan() || song_bpm <= 0.0 {
        return 1.0;
    }
    let mut r = song_bpm / bpm;
    while r > 1.5 {
        r /= 2.0;
    }
    while r < 0.75 {
        r *= 2.0;
    }
    r
}

/// Seconds from `pos` (seconds on the time scale) to the next beat at `bpm`.
pub fn to_next_beat(pos: f64, bpm: f64, start_offset: f64) -> f64 {
    let beat = 60.0 / bpm;
    let into = ((pos - start_offset) % beat + beat) % beat;
    if into < 1e-3 {
        0.0
    } else {
        beat - into
    }
}

/// The shortest sound Sync changes (seconds), and the longest it looks for a tempo in.
pub const MIN_SECONDS: f64 = 1.0;
pub const MAX_SECONDS: f64 = 120.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_comes_to_the_songs_tempo_by_the_nearest_groove() {
        assert_eq!(sync_rate(Some(120.0), 120.0), 1.0);
        assert!((sync_rate(Some(100.0), 120.0) - 1.2).abs() < 1e-12);
        // Double and half time: the same groove.
        assert_eq!(sync_rate(Some(60.0), 120.0), 1.0);
        assert_eq!(sync_rate(Some(240.0), 120.0), 1.0);
        assert!((sync_rate(Some(170.0), 90.0) - 90.0 / 85.0).abs() < 1e-12);
        assert_eq!(sync_rate(None, 120.0), 1.0);
        assert_eq!(sync_rate(Some(0.0), 120.0), 1.0);
    }

    #[test]
    fn the_next_beat_is_ahead_unless_on_one() {
        assert_eq!(to_next_beat(0.0, 120.0, 0.0), 0.0);
        assert!((to_next_beat(0.1, 120.0, 0.0) - 0.4).abs() < 1e-9);
        assert!((to_next_beat(0.6, 120.0, 0.25) - 0.15).abs() < 1e-9);
        assert!((to_next_beat(-0.1, 120.0, 0.0) - 0.1).abs() < 1e-9);
    }
}
