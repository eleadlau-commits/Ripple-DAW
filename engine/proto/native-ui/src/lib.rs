//! The shared half of the native UI prototype: the 500-track song, the scripted run both
//! toolkits play frame by frame, the frame-time statistics and the process's peak memory.
//!
//! The song and the script match `app/web/lite/bench-ui.js` (today's page), so the three
//! numbers compare like with like: the same tracks, clips, notes, scrolls and zooms.

use std::time::{Duration, Instant};

pub const TRACKS: usize = 500;
pub const CLIPS_PER_TRACK: usize = 24;
pub const NOTES_PER_CLIP: usize = 32;
/// Each clip is 32 beats long, one every 40 beats (shifted by a beat per track, in eights).
pub const CLIP_BEATS: f32 = 32.0;
pub const CLIP_EVERY: f32 = 40.0;
pub const SONG_BEATS: f32 = 1024.0;
/// Frames in a run: 20 s of script at 60 steps a second. The script advances one step per
/// frame drawn, so every toolkit draws the same 1,200 pictures however fast it goes.
pub const FRAMES: usize = 1200;
pub const STEPS_PER_SECOND: f32 = 60.0;

/// Layout, in logical pixels (Workspace's own sizes: `app/web/lite/view.js`).
pub const RULER_H: f32 = 50.0;
pub const TRACK_H: f32 = 72.0;
pub const HEAD_W: f32 = 220.0;
/// Space above the arrangement for the app's top bar and transport, so the arrangement is the
/// size it is in today's page at 1600 x 900 (bench-ui.js reports 1392 x 666 there).
pub const CHROME_H: f32 = 234.0;

#[derive(Clone)]
pub struct Note {
    /// Beat in the clip, length in beats, pitch 0..127.
    pub t: f32,
    pub d: f32,
    pub p: u8,
}

#[derive(Clone)]
pub struct Clip {
    pub at: f32,
    pub len: f32,
    pub name: String,
    pub notes: Vec<Note>,
    /// Lowest and highest pitch, so a clip draws its notes over its height.
    pub lo: u8,
    pub hi: u8,
}

#[derive(Clone)]
pub struct Track {
    pub name: String,
    pub colour: [u8; 3],
    pub mute: bool,
    pub solo: bool,
    pub arm: bool,
    pub volume: f32,
    pub clips: Vec<Clip>,
}

/// A small deterministic generator (the page's bench uses the same one).
pub struct Rng(u32);
impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed.max(1))
    }
    pub fn next_u32(&mut self) -> u32 {
        // xorshift32
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: u32) -> u32 {
        self.next_u32() % n
    }
}

const PALETTE: [[u8; 3]; 8] = [
    [0xff, 0x8a, 0x5c],
    [0xf5, 0xe6, 0x63],
    [0x7c, 0xd9, 0x92],
    [0x46, 0xd1, 0xe0],
    [0x6c, 0x9c, 0xff],
    [0xb4, 0x8c, 0xff],
    [0xff, 0x7a, 0xc6],
    [0xc9, 0xcf, 0xdb],
];

pub fn song() -> Vec<Track> {
    let mut rng = Rng::new(0x5eed);
    (0..TRACKS)
        .map(|l| {
            let clips = (0..CLIPS_PER_TRACK)
                .map(|c| {
                    let notes: Vec<Note> = (0..NOTES_PER_CLIP)
                        .map(|n| Note {
                            t: n as f32,
                            d: 0.5 + rng.below(4) as f32 * 0.25,
                            p: 48 + rng.below(24) as u8,
                        })
                        .collect();
                    let lo = notes.iter().map(|n| n.p).min().unwrap_or(60);
                    let hi = notes.iter().map(|n| n.p).max().unwrap_or(60);
                    Clip {
                        at: c as f32 * CLIP_EVERY + (l % 8) as f32,
                        len: CLIP_BEATS,
                        name: format!("Clip {}", c + 1),
                        notes,
                        lo,
                        hi,
                    }
                })
                .collect();
            Track {
                name: format!("Track {}", l + 1),
                colour: PALETTE[l % 8],
                mute: l % 7 == 3,
                solo: l % 11 == 5,
                arm: l % 13 == 7,
                volume: 0.5 + 0.4 * ((l as f32) * 0.37).sin(),
                clips,
            }
        })
        .collect()
}

/// Where the view is at one step of the script.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewAt {
    /// Beats at the left edge of the timeline, pixels per beat, pixels scrolled down.
    pub scroll_x: f32,
    pub ppb: f32,
    pub scroll_y: f32,
    /// The playhead, in beats.
    pub playhead: f32,
}

/// The script, by step: 0..8 s scroll down through all 500 tracks and back; 8..14 s zoom in
/// eightfold and back out around the middle; 14..20 s scroll along the song, playing.
pub fn view_at(step: usize, height: f32) -> ViewAt {
    let t = step as f32 / STEPS_PER_SECOND;
    let pi = std::f32::consts::PI;
    let max_y = (TRACKS as f32 * TRACK_H - (height - RULER_H)).max(0.0);
    let ppb0 = 12.0;
    if t < 8.0 {
        ViewAt {
            scroll_x: 0.0,
            ppb: ppb0,
            scroll_y: (1.0 - (pi * t / 4.0).cos()) / 2.0 * max_y,
            playhead: t * 2.0,
        }
    } else if t < 14.0 {
        let ppb = ppb0 * 2f32.powf(3.0 * (pi * (t - 8.0) / 6.0).sin());
        // Zoom about beat 64, kept at the same place on screen.
        let anchor = 64.0;
        let at = (anchor - 0.0) * ppb0; // its x at the start
        ViewAt {
            scroll_x: anchor - at / ppb,
            ppb,
            scroll_y: max_y / 2.0,
            playhead: t * 2.0,
        }
    } else {
        ViewAt {
            scroll_x: (t - 14.0) / 6.0 * 600.0,
            ppb: ppb0,
            scroll_y: max_y / 2.0,
            playhead: (t - 14.0) / 6.0 * 600.0 + 20.0,
        }
    }
}

/// A track's meter at a step (a level 0..1 that moves every frame, as a playing song's do).
pub fn meter_at(step: usize, lane: usize) -> f32 {
    0.5 + 0.5 * ((step as f32) * 0.1 + lane as f32 * 0.7).sin()
}

/// Frame times, collected through a run.
pub struct Run {
    pub toolkit: &'static str,
    started: Option<Instant>,
    last: Option<Instant>,
    pub intervals: Vec<f64>,
    pub work: Vec<f64>,
    pub step: usize,
    pub build: Duration,
}

impl Run {
    pub fn new(toolkit: &'static str, build: Duration) -> Self {
        Run {
            toolkit,
            started: None,
            last: None,
            intervals: Vec::with_capacity(FRAMES),
            work: Vec::with_capacity(FRAMES),
            step: 0,
            build,
        }
    }
    /// Marks the start of a frame; returns the step to draw, or None once the run is over.
    pub fn frame(&mut self) -> Option<usize> {
        let now = Instant::now();
        if self.started.is_none() {
            self.started = Some(now);
        }
        if let Some(l) = self.last {
            self.intervals.push((now - l).as_secs_f64() * 1e3);
        }
        self.last = Some(now);
        if self.step >= FRAMES {
            return None;
        }
        let s = self.step;
        self.step += 1;
        Some(s)
    }
    pub fn add_work(&mut self, d: Duration) {
        self.work.push(d.as_secs_f64() * 1e3);
    }
    pub fn done(&self) -> bool {
        self.step >= FRAMES
    }
    pub fn report(&self, width: f32, height: f32, scale: f32) -> String {
        let total = self
            .started
            .zip(self.last)
            .map(|(a, b)| (b - a).as_secs_f64())
            .unwrap_or(0.0);
        let (peak, now) = memory();
        format!(
            "{{\"toolkit\":\"{}\",\"frames\":{},\"seconds\":{:.3},\"fps\":{:.1},\"interval\":{},\"work\":{},\"over16ms\":{},\"over8ms\":{},\"peakMB\":{:.1},\"endMB\":{:.1},\"buildMs\":{:.1},\"window\":[{},{}],\"scale\":{}}}",
            self.toolkit,
            self.intervals.len(),
            total,
            self.intervals.len() as f64 / total.max(1e-9),
            stats(&self.intervals),
            stats(&self.work),
            self.intervals.iter().filter(|&&x| x > 1000.0 / 60.0).count(),
            self.intervals.iter().filter(|&&x| x > 1000.0 / 120.0).count(),
            peak,
            now,
            self.build.as_secs_f64() * 1e3,
            width,
            height,
            scale
        )
    }
}

/// `{"mean":..,"p50":..,"p95":..,"p99":..,"max":..}` in milliseconds.
pub fn stats(v: &[f64]) -> String {
    if v.is_empty() {
        return "null".into();
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| s[((s.len() - 1) as f64 * p).round() as usize];
    format!(
        "{{\"mean\":{:.3},\"p50\":{:.3},\"p95\":{:.3},\"p99\":{:.3},\"max\":{:.3}}}",
        s.iter().sum::<f64>() / s.len() as f64,
        q(0.5),
        q(0.95),
        q(0.99),
        s[s.len() - 1]
    )
}

/// The process's peak and current memory in MB (working set on Windows, resident on Linux).
#[cfg(windows)]
pub fn memory() -> (f64, f64) {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: a zeroed counters struct with its size set, filled by the call.
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) != 0 {
            return (
                c.PeakWorkingSetSize as f64 / 1048576.0,
                c.WorkingSetSize as f64 / 1048576.0,
            );
        }
    }
    (0.0, 0.0)
}

#[cfg(not(windows))]
pub fn memory() -> (f64, f64) {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = |key: &str| {
        s.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|n| n.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    (kb("VmHWM:") / 1024.0, kb("VmRSS:") / 1024.0)
}

/// Where the report goes: `--out <file>` (else standard output).
pub fn write_report(json: &str) {
    let args: Vec<String> = std::env::args().collect();
    match args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
    {
        Some(p) => {
            if let Err(e) = std::fs::write(p, json) {
                eprintln!("couldn't write {p}: {e}");
            }
        }
        None => println!("{json}"),
    }
}

/// `--hold`: keep the window open and looping after the run (to look at it).
pub fn hold() -> bool {
    std::env::args().any(|a| a == "--hold")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_song_has_500_tracks_of_24_clips() {
        let s = song();
        assert_eq!(s.len(), 500);
        assert!(s
            .iter()
            .all(|t| t.clips.len() == 24 && t.clips.iter().all(|c| c.notes.len() == 32)));
        assert!(s
            .iter()
            .flat_map(|t| &t.clips)
            .all(|c| c.at + c.len <= SONG_BEATS));
    }

    #[test]
    fn the_script_reaches_the_bottom_and_zooms_eightfold() {
        let h = 900.0;
        let max_y = TRACKS as f32 * TRACK_H - (h - RULER_H);
        let mid = view_at(4 * 60, h);
        assert!((mid.scroll_y - max_y).abs() < 1.0);
        let zoomed = view_at(11 * 60, h);
        assert!((zoomed.ppb - 96.0).abs() < 0.5);
        assert!(view_at(FRAMES - 1, h).scroll_x > 590.0);
    }

    #[test]
    fn stats_are_quantiles() {
        let v: Vec<f64> = (1..=100).map(|x| x as f64).collect();
        assert!(stats(&v).contains("\"p50\":51.000"));
    }
}

#[cfg(test)]
mod twin {
    /// The page's bench-ui.test.mjs checks the same numbers: the two generators agree.
    #[test]
    fn first_notes_match_the_page() {
        let s = super::song();
        let n: Vec<(f32, u8)> = s[0].clips[0].notes[..4].iter().map(|n| (n.d, n.p)).collect();
        let last = &s[499].clips[23].notes[31];
        assert_eq!(n, vec![(1.25, 52), (1.25, 70), (1.0, 54), (0.75, 56)]);
        assert_eq!((last.d, last.p), (1.25, 69));
    }
}
